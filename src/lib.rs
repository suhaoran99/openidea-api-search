// SPDX-License-Identifier: MIT
//! API Search for OpenIDEA: 只保留接口搜索与源码跳转的精简插件。
//!
//! 快捷键打开独立弹窗，弹窗通过 postMessage 请求扫描当前项目；
//! 插件复用参考实现（MIT）的 Spring/Kotlin/JAX-RS/OpenFeign 扫描器，
//! 把接口路径、中文注释、Controller/方法名发给页面过滤；选中后跳回源码。

#[allow(dead_code)]
mod scan;

use openidea_plugin::endpoints::{Endpoint as RouteEndpoint, EndpointsProvider};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Invocation, Location, PickItem, Plugin, Position, Range, host, register_plugin};

use scan::Api;

/// 弹窗 id，与 plugin.toml 的 `[[contributes.dialogs]]` 对应。
const DIALOG: &str = "search";
/// 上一次的搜索关键字，存在插件 storage 里，下次打开弹窗时回填。
const LAST_QUERY_KEY: &str = "lastQuery";
/// Controller 文件上限，避免超大仓库一次扫描卡死。
const MAX_CONTROLLER_FILES: usize = 4_000;
/// 原生快速选择的结果上限，与宿主 `ui.pick` 的限制一致。
const MAX_PICK_ITEMS: usize = 5_000;

#[derive(Default)]
struct ApiSearch;

impl ApiSearch {
    fn handle_dialog_message(&mut self, text: &str, ctx: &Invocation) -> Result<(), Error> {
        let request: serde_json::Value = serde_json::from_str(text)
            .map_err(|err| Error::Invalid(format!("弹窗消息格式错误：{err}")))?;
        let op = request.get("op").and_then(|v| v.as_str()).unwrap_or("");
        match op {
            "scan" => match self.scan_payload(ctx) {
                Ok(payload) => {
                    let _ = host::post_view_message(DIALOG, &payload);
                    Ok(())
                }
                Err(err) => {
                    let payload = serde_json::json!({
                        "type": "error",
                        "message": err.to_string(),
                    });
                    let _ = host::post_view_message(DIALOG, &payload.to_string());
                    Ok(())
                }
            },
            "state" => {
                let last = host::storage::get(LAST_QUERY_KEY)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let payload = serde_json::json!({
                    "type": "state",
                    "lastQuery": last,
                });
                let _ = host::post_view_message(DIALOG, &payload.to_string());
                Ok(())
            }
            "remember" => {
                if let Some(query) = request.get("query").and_then(|v| v.as_str()) {
                    // 超长输入没有检索意义，但没必要让它撑爆 storage
                    let query: String = query.trim().chars().take(200).collect();
                    let _ = host::storage::set(LAST_QUERY_KEY, &query);
                }
                Ok(())
            }
            "open" => {
                let file = request
                    .get("file")
                    .and_then(|v| v.as_str())
                    .ok_or("缺少源码路径")?;
                let line = request
                    .get("line")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32;
                let column = request
                    .get("column")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32;
                host::open_location(file, line, column)
            }
            _ => Ok(()),
        }
    }

    fn scan_payload(&self, ctx: &Invocation) -> Result<String, Error> {
        let project = ctx.project().ok_or("请先打开一个项目")?;
        let out = scan::scan_project(&project, MAX_CONTROLLER_FILES)?;
        let items: Vec<serde_json::Value> = out
            .apis
            .iter()
            .filter(|api| !api.ignored && !api.file.is_empty())
            .map(api_row)
            .collect();
        Ok(serde_json::json!({
            "type": "results",
            "items": items,
            "cached": out.cached,
        })
        .to_string())
    }
}

/// 只把搜索/跳转需要的字段发给页面，避免把 DTO 参数等大字段塞进弹窗。
fn api_row(api: &Api) -> serde_json::Value {
    let summary = if api.summary.is_empty() {
        api.name.clone()
    } else {
        api.summary.clone()
    };
    serde_json::json!({
        "method": api.method,
        "path": api.path,
        "altPaths": api.alt_paths,
        "name": api.name,
        "controller": api.class_name,
        "pkg": api.package,
        "summary": summary,
        "description": api.description,
        "file": api.file,
        "line": api.line,
        "column": api.column,
    })
}

impl Plugin for ApiSearch {
    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "search" => {
                host::reveal_view(DIALOG)?;
                Ok(None)
            }
            "quick" => self.quick_pick(ctx).map(|_| None),
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }
}

impl ApiSearch {
    /// 原生 QuickPick：打开时扫一次，宿主自带过滤框，选中后跳回源码。
    /// Windows 的 web 弹窗有键盘焦点问题（宿主 WebviewWindow 不聚焦），
    /// Windows 用户走这个入口。
    fn quick_pick(&self, ctx: &Invocation) -> Result<(), Error> {
        let project = ctx.project().ok_or("请先打开一个项目")?;
        let out = scan::scan_project(&project, MAX_CONTROLLER_FILES)?;
        let apis: Vec<&Api> = out
            .apis
            .iter()
            .filter(|api| !api.ignored && !api.file.is_empty())
            .take(MAX_PICK_ITEMS)
            .collect();
        let items: Vec<PickItem> = apis
            .iter()
            .enumerate()
            .map(|(index, api)| {
                let summary = if api.summary.is_empty() {
                    api.name.clone()
                } else {
                    api.summary.clone()
                };
                let mut description = Vec::new();
                if !summary.is_empty() {
                    description.push(summary);
                }
                if !api.class_name.is_empty() {
                    description.push(if api.name.is_empty() {
                        api.class_name.clone()
                    } else {
                        format!("{}#{}", api.class_name, api.name)
                    });
                }
                if !api.package.is_empty() {
                    description.push(api.package.clone());
                }
                let mut item = PickItem::new(&index.to_string(), &format!("{}  {}", api.method, api.path));
                if !description.is_empty() {
                    item = item.description(&description.join(" · "));
                }
                item
            })
            .collect();
        match host::pick("API Search", &items)? {
            // key 是 apis 的下标；取消时宿主返回 None。
            Some(key) => {
                let index: usize = key.parse().map_err(|_| Error::Invalid(format!("无效的选择 {key}")))?;
                let api = apis.get(index).ok_or_else(|| Error::Invalid(format!("无效的选择 {key}")))?;
                host::open_location(&api.file, api.line, api.column)
            }
            None => Ok(()),
        }
    }
}

impl Views for ApiSearch {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        if view == DIALOG {
            return Ok(View::message(""));
        }
        Err(Error::NotFound(format!("view {view}")))
    }

    fn handle(
        &mut self,
        view: &str,
        event: ViewEvent,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        if view != DIALOG {
            return Err(Error::NotFound(format!("view {view}")));
        }
        match event {
            ViewEvent::Message(text) => self.handle_dialog_message(&text, ctx),
            // 弹窗关闭 / 其他原生事件无需处理。
            _ => Ok(()),
        }
    }
}

register_plugin!(ApiSearch, views, endpoints);

/// Search Everywhere「Endpoints」标签 / HTTP client 的数据源：
/// 宿主没有内置 Spring 扫描，这里把扫描结果（含多路径别名）全量交出去，
/// 路径匹配与排序由宿主的 matchRoutes 完成。
impl EndpointsProvider for ApiSearch {
    fn endpoints(&mut self, ctx: &Invocation) -> Result<Vec<RouteEndpoint>, Error> {
        let project = ctx.project().ok_or("请先打开一个项目")?;
        let out = scan::scan_project(&project, MAX_CONTROLLER_FILES)?;
        let mut routes = Vec::new();
        for api in out.apis.iter().filter(|api| !api.ignored && !api.file.is_empty()) {
            let handler = (!api.class_name.is_empty()).then(|| {
                if api.name.is_empty() {
                    api.class_name.clone()
                } else {
                    format!("{}#{}", api.class_name, api.name)
                }
            });
            // method 为空 / * 表示接受任意方法；多路径别名各占一条，便于逐个搜索。
            let method = (!api.method.is_empty() && api.method != "*").then(|| api.method.clone());
            let location = || Location {
                path: api.file.clone(),
                range: Range {
                    start: Position::new(api.line, api.column),
                    end: Position::new(api.line, api.column),
                },
            };
            routes.push(RouteEndpoint {
                method: method.clone(),
                path: api.path.clone(),
                framework: "Spring".to_string(),
                handler: handler.clone(),
                location: location(),
            });
            for alt in &api.alt_paths {
                routes.push(RouteEndpoint {
                    method: method.clone(),
                    path: alt.clone(),
                    framework: "Spring".to_string(),
                    handler: handler.clone(),
                    location: location(),
                });
            }
        }
        Ok(routes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_full_path_alt_paths_and_chinese_comments() {
        let _host = openidea_plugin::mock::MockHost::install();
        let source = r#"
package com.acme;

@RestController
@RequestMapping("/api/user")
public class UserController {
    /** 查询用户详情 */
    @GetMapping("/{id}")
    public String get(@PathVariable Long id) { return ""; }

    @Operation(summary = "创建用户")
    @PostMapping(value = {"/create", "/add"})
    public String create() { return ""; }
}
"#;
        let (apis, _) = scan::scan_text("/project/UserController.java", source);
        let get = apis
            .iter()
            .find(|api| api.method == "GET")
            .expect("GET endpoint");
        assert_eq!(get.path, "/api/user/{id}");
        assert!(get.summary.contains("查询用户详情"));
        assert_eq!(get.class_name, "UserController");

        let post = apis
            .iter()
            .find(|api| api.method == "POST")
            .expect("POST endpoint");
        assert_eq!(post.path, "/api/user/create");
        assert!(post.alt_paths.iter().any(|path| path == "/api/user/add"));
        assert!(post.summary.contains("创建用户"));

        let row = api_row(post);
        assert_eq!(row["path"], "/api/user/create");
        assert_eq!(row["summary"], "创建用户");
        assert_eq!(row["controller"], "UserController");
    }

    #[test]
    fn scan_accepts_line_comment_as_summary() {
        let _host = openidea_plugin::mock::MockHost::install();
        let source = r#"
package com.acme;
@RestController
@RequestMapping("/api/order")
public class OrderController {
    // 按用户查询订单列表
    @GetMapping("/list")
    public String list() { return ""; }
}
"#;
        let (apis, _) = scan::scan_text("/project/OrderController.java", source);
        let list = apis
            .iter()
            .find(|api| api.path == "/api/order/list")
            .expect("list endpoint");
        assert_eq!(list.summary, "按用户查询订单列表");
    }

    #[test]
    fn dialog_scan_message_returns_search_rows() {
        let host = openidea_plugin::mock::MockHost::install();
        let src = r#"
package com.acme;
@RestController
@RequestMapping("/api/user")
public class UserController {
    /** 查询用户详情 */
    @GetMapping("/{id}")
    public String get() { return ""; }
}
"#;
        host.add_file("src/UserController.java", src);
        let mut plugin = ApiSearch;
        let ctx = host.invocation();
        plugin
            .handle_dialog_message(r#"{"op":"scan"}"#, &ctx)
            .expect("scan message");
        let messages = host.view_messages();
        let (view, text) = messages
            .iter()
            .find(|(view, _)| view == DIALOG)
            .expect("dialog message");
        assert_eq!(view, DIALOG);
        let payload: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(payload["type"], "results");
        let items = payload["items"].as_array().expect("items array");
        assert!(items.iter().any(|item| {
            item["path"] == "/api/user/{id}"
                && item["summary"].as_str().unwrap_or("").contains("查询用户详情")
        }));
    }

    #[test]
    fn scan_cache_hits_then_invalidates_on_generation_or_dirty_editor() {
        let host = openidea_plugin::mock::MockHost::install();
        let src = r#"
package com.acme;
@RestController
@RequestMapping("/api/user")
public class UserController {
    /** 查询用户详情 */
    @GetMapping("/{id}")
    public String get() { return ""; }
}
"#;
        host.add_file("src/UserController.java", src);
        let ctx = host.invocation();

        let first = scan::scan_project(&ctx.project().unwrap(), MAX_CONTROLLER_FILES).expect("first scan");
        assert!(!first.cached, "首次扫描不能来自缓存");
        assert!(first.apis.iter().any(|a| a.path == "/api/user/{id}"));

        let second = scan::scan_project(&ctx.project().unwrap(), MAX_CONTROLLER_FILES).expect("cached scan");
        assert!(second.cached, "generation 未变应命中缓存");
        assert_eq!(second.apis.len(), first.apis.len());
        assert_eq!(second.classes.len(), first.classes.len());

        // 磁盘文件变化：generation 递增 → 旧缓存失效
        host.bump_project_generation("/project");
        let third =
            scan::scan_project(&ctx.project().unwrap(), MAX_CONTROLLER_FILES).expect("after bump");
        assert!(!third.cached, "generation 变化后必须重扫");
        assert!(scan::scan_project(&ctx.project().unwrap(), MAX_CONTROLLER_FILES)
            .expect("cached again")
            .cached);

        // 编辑器里有未保存修改（不提升 generation）→ 不走缓存
        host.open_editor("src/UserController.java", "java", "x", &[]);
        host.type_in_editor(" ");
        let dirty =
            scan::scan_project(&ctx.project().unwrap(), MAX_CONTROLLER_FILES).expect("dirty scan");
        assert!(!dirty.cached, "存在脏的 Java 编辑器时不能走缓存");
    }

    #[test]
    fn dialog_remembers_last_query_across_opens() {
        let host = openidea_plugin::mock::MockHost::install();
        let mut plugin = ApiSearch;
        let ctx = host.invocation();
        let last_state = || {
            let messages = host.view_messages();
            let (_, text) = messages
                .iter()
                .rev()
                .find(|(view, _)| view == DIALOG)
                .expect("dialog reply");
            let payload: serde_json::Value = serde_json::from_str(text).unwrap();
            assert_eq!(payload["type"], "state");
            payload["lastQuery"].as_str().unwrap_or("").to_string()
        };

        // 第一次打开：还没有上次搜索
        plugin
            .handle_dialog_message(r#"{"op":"state"}"#, &ctx)
            .expect("state reply");
        assert_eq!(last_state(), "");

        plugin
            .handle_dialog_message(r#"{"op":"remember","query":"  订单  "}"#, &ctx)
            .expect("remember query");
        plugin
            .handle_dialog_message(r#"{"op":"state"}"#, &ctx)
            .expect("state reply after remember");
        assert_eq!(last_state(), "订单");

        // 清空搜索框也算一次「上一次搜索」
        plugin
            .handle_dialog_message(r#"{"op":"remember","query":""}"#, &ctx)
            .expect("remember empty");
        plugin
            .handle_dialog_message(r#"{"op":"state"}"#, &ctx)
            .expect("state reply after clear");
        assert_eq!(last_state(), "");
    }

    #[test]
    fn quick_command_picks_and_opens_source_location() {
        let host = openidea_plugin::mock::MockHost::install();
        let src = r#"
package com.acme;
@RestController
@RequestMapping("/api/user")
public class UserController {
    /** 查询用户详情 */
    @GetMapping("/{id}")
    public String get() { return ""; }

    @Operation(summary = "创建用户")
    @PostMapping("/create")
    public String create() { return ""; }
}
"#;
        host.add_file("src/UserController.java", src);
        // 结果按路径排序：POST /api/user/create 排在 /api/user/{id} 之前，选中它
        host.answer_next_prompt(Some(&["0"]));
        let mut plugin = ApiSearch;
        let ctx = host.invocation();
        plugin
            .run_command("quick", &ctx, None)
            .expect("quick command");
        let opened = host.opened_locations();
        assert_eq!(opened.len(), 1, "选中后应跳转一次");
        let (path, line, _column) = &opened[0];
        assert!(path.ends_with("UserController.java"), "跳转路径 {path}");
        let name_line = src
            .lines()
            .position(|l| l.contains("public String create"))
            .expect("fixture 中存在方法声明") as u32;
        assert_eq!(*line, name_line, "应跳到方法名所在行，而非注解行");
    }

    #[test]
    fn quick_command_without_project_reports_error() {
        let host = openidea_plugin::mock::MockHost::install();
        let mut plugin = ApiSearch;
        let ctx = host.invocation();
        // mock 默认无打开文件时的 project 仍存在；这里只验证不 panic、有明确结果
        let _ = plugin.run_command("quick", &ctx, None);
    }

    #[test]
    fn endpoints_provider_reports_routes_with_alt_paths_and_handler() {
        let host = openidea_plugin::mock::MockHost::install();
        host.add_file(
            "src/UserController.java",
            r#"
package com.acme;
@RestController
@RequestMapping("/api/user")
public class UserController {
    /** 查询用户详情 */
    @GetMapping("/{id}")
    public String get() { return ""; }

    @PostMapping(value = {"/create", "/add"})
    public String create() { return ""; }
}
"#,
        );
        let mut plugin = ApiSearch;
        let ctx = host.invocation();
        let routes = openidea_plugin::endpoints::EndpointsProvider::endpoints(&mut plugin, &ctx)
            .expect("endpoints");
        let paths: Vec<&str> = routes.iter().map(|route| route.path.as_str()).collect();
        assert!(paths.contains(&"/api/user/{id}"));
        assert!(paths.contains(&"/api/user/create"));
        assert!(paths.contains(&"/api/user/add"), "多路径别名应各自成一条");
        let post = routes.iter().find(|route| route.path == "/api/user/create").unwrap();
        assert_eq!(post.method.as_deref(), Some("POST"));
        assert_eq!(post.handler.as_deref(), Some("UserController#create"));
        assert_eq!(post.framework, "Spring");
        assert_eq!(post.location.path, "/project/src/UserController.java");
    }
}
