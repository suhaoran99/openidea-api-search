// SPDX-License-Identifier: MIT
//! API Search for OpenIDEA: 只保留接口搜索与源码跳转的精简插件。
//!
//! 快捷键打开独立弹窗，弹窗通过 postMessage 请求扫描当前项目；
//! 插件复用参考实现（MIT）的 Spring/Kotlin/JAX-RS/OpenFeign 扫描器，
//! 把接口路径、中文注释、Controller/方法名发给页面过滤；选中后跳回源码。

#[allow(dead_code)]
mod scan;

use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Invocation, Plugin, host, register_plugin};

use scan::Api;

/// 弹窗 id，与 plugin.toml 的 `[[contributes.dialogs]]` 对应。
const DIALOG: &str = "search";
/// Controller 文件上限，避免超大仓库一次扫描卡死。
const MAX_CONTROLLER_FILES: usize = 4_000;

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
        _ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "search" => {
                host::reveal_view(DIALOG)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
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

register_plugin!(ApiSearch, views);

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
}
"#,
        );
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
}
