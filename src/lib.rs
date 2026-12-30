// SPDX-License-Identifier: MIT
//! API Search for OpenIDEA: 只保留接口搜索与源码跳转的精简插件。
//!
//! 两个入口，各绑一个快捷键：
//!
//! - `search`：宿主原生的单层搜索弹窗（`ui.pick-search`，API 1.26）。
//!   打开即是「列表 + 过滤框」，输入即过滤、回车即跳转。Windows 上打开即可打字。
//! - `search-web`：自绘的网页弹窗（`view-provider`）。徽标、高亮、驼峰模糊匹配
//!   都由页面自己画，代价是 Windows 上宿主不给 WebView 键盘焦点，需点一下输入框。
//!
//! 两条通道共用参考实现（MIT）的 Spring/Kotlin/JAX-RS/OpenFeign 扫描器。

#[allow(dead_code)]
mod scan;

use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Invocation, PickItem, PickPage, Plugin, host, register_plugin};

use scan::Api;

/// 网页弹窗 id，与 plugin.toml 的 `[[contributes.dialogs]]` 的 id 对应。
const DIALOG: &str = "search-web-dialog";
/// 上一次的搜索关键字，存在插件 storage 里，下次打开弹窗时回填。
const LAST_QUERY_KEY: &str = "lastQuery";
/// Controller 文件上限，避免超大仓库一次扫描卡死。
const MAX_CONTROLLER_FILES: usize = 4_000;
/// 打开原生弹窗时预置的条数：让弹窗一打开就有内容可看。
const INITIAL_ITEMS: usize = 50;
/// 每次过滤返回给宿主的候选条数上限，避免一次回调塞爆 IPC。
const MAX_PAGE_ITEMS: usize = 300;

#[derive(Default)]
struct ApiSearch;

impl Plugin for ApiSearch {
    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            // 原生单层弹窗：Windows 上打开即可打字。
            "search" => self.native_search(ctx).map(|_| None),
            // 自绘网页弹窗：样式更花，Windows 上需点一下输入框。
            "search-web" => {
                host::reveal_view(DIALOG)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }
}

impl ApiSearch {
    /// 原生单层搜索弹窗。
    ///
    /// 用 `ui.pick-search` 而不是 `ui.input` + `ui.pick`：后者是两层弹窗，用户要先在
    /// 输入框里敲字、确定，再在列表里选一次；前者打开就是「列表 + 过滤框」。
    fn native_search(&self, ctx: &Invocation) -> Result<(), Error> {
        let project = ctx.project().ok_or("请先打开一个项目")?;
        let out = scan::scan_project(&project, MAX_CONTROLLER_FILES)?;
        let apis: Vec<Api> = out
            .apis
            .into_iter()
            .filter(|api| !api.ignored && !api.file.is_empty())
            .collect();

        if apis.is_empty() {
            return Err(Error::Failed(
                "没有扫描到 Spring 接口，请确认项目里有 Controller".to_owned(),
            ));
        }

        // 上次关键字只用于给宿主一个默认排序，不预填到输入框。
        let last = host::storage::get(LAST_QUERY_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();

        let initial: Vec<PickItem> = ranked(&apis, &last)
            .into_iter()
            .take(INITIAL_ITEMS)
            .map(pick_item)
            .collect();

        let picked = host::pick_search(
            "API Search: 接口路径 / 中文注释 / Controller / 方法名",
            &initial,
            false,
            |text, _cursor| {
                // 宿主在用户输入停顿后回调：按插件自己的规则过滤 + 排序，返回一页。
                let query = text.trim();
                if !query.is_empty() {
                    let _ = host::storage::set(
                        LAST_QUERY_KEY,
                        &query.chars().take(200).collect::<String>(),
                    );
                }
                let items: Vec<PickItem> = ranked(&apis, query)
                    .into_iter()
                    .take(MAX_PAGE_ITEMS)
                    .map(pick_item)
                    .collect();
                Ok(PickPage { items, next: None })
            },
        )?;

        let Some(key) = picked.and_then(|keys| keys.into_iter().next()) else {
            return Ok(()); // 取消 / Esc
        };
        let api = apis
            .iter()
            .find(|api| api_key(api) == key)
            .ok_or_else(|| Error::Invalid(format!("无效的选择 {key}")))?;
        host::open_location(&api.file, api.line, api.column)
    }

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

/// 条目的稳定标识：跨查询保持不变，宿主才能把同一条结果对上。
fn api_key(api: &Api) -> String {
    format!("{}:{}:{}", api.file, api.line, api.column)
}

/// 拼装成宿主列表的一行。
///
/// 宿主的原生 picker 每行只有两段文本：`label` 是主标题，`description` 是下面一行灰字。
/// 插件能控制的就是这两段文本，排版固定为：
///
/// ```text
/// GET  /api/user/detail
///      查询用户详情 · UserController#detail
/// ```
fn pick_item(api: &Api) -> PickItem {
    let label = format!("{}  {}", api.method, api.path);
    let mut parts: Vec<String> = Vec::new();
    let summary = if api.summary.is_empty() {
        api.description.clone()
    } else {
        api.summary.clone()
    };
    if !summary.is_empty() {
        parts.push(summary);
    }
    if !api.class_name.is_empty() {
        if api.name.is_empty() {
            parts.push(api.class_name.clone());
        } else {
            parts.push(format!("{}#{}", api.class_name, api.name));
        }
    }
    if !api.package.is_empty() {
        parts.push(api.package.clone());
    }
    let item = PickItem::new(&api_key(api), &label);
    if parts.is_empty() {
        item
    } else {
        item.description(&parts.join(" · "))
    }
}

/// 按关键词过滤并排序。
///
/// 排序优先级（与插件文档一致）：
/// 1. 路径完全匹配 2. 路径前缀 3. 路径包含 4. 注释包含 5. 方法名/类名 6. 其他
fn ranked<'a>(apis: &'a [Api], query: &str) -> Vec<&'a Api> {
    let query = query.trim().to_lowercase();
    let terms: Vec<&str> = query.split_whitespace().collect();

    let mut scored: Vec<(u8, &Api)> = Vec::new();
    for api in apis {
        let haystack = haystack(api);
        if !terms.iter().all(|term| haystack.contains(term)) {
            continue;
        }
        scored.push((score(api, &query), api));
    }
    // 同分时按路径排，保证结果稳定。
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.path.cmp(&b.1.path)));
    scored.into_iter().map(|(_, api)| api).collect()
}

/// 接口的可检索文本：路径、别名、注释、方法名、类名、包名。
fn haystack(api: &Api) -> String {
    let mut text = String::with_capacity(256);
    text.push_str(&api.path);
    text.push('\n');
    for alt in &api.alt_paths {
        text.push_str(alt);
        text.push('\n');
    }
    text.push_str(&api.summary);
    text.push('\n');
    text.push_str(&api.description);
    text.push('\n');
    text.push_str(&api.method);
    text.push('\n');
    text.push_str(&api.name);
    text.push('\n');
    text.push_str(&api.class_name);
    text.push('\n');
    text.push_str(&api.package);
    text.to_lowercase()
}

fn score(api: &Api, query: &str) -> u8 {
    if query.is_empty() {
        return 6;
    }
    let path = api.path.to_lowercase();
    if path == query {
        return 0;
    }
    if path.starts_with(query) {
        return 1;
    }
    if path.contains(query) {
        return 2;
    }
    let comment = format!("{}\n{}", api.summary, api.description).to_lowercase();
    if comment.contains(query) {
        return 3;
    }
    let names = format!("{}\n{}", api.class_name, api.name).to_lowercase();
    if names.contains(query) {
        return 4;
    }
    5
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

    fn api(path: &str, method: &str, summary: &str, name: &str) -> Api {
        Api {
            name: name.to_owned(),
            method: method.to_owned(),
            path: path.to_owned(),
            alt_paths: vec![],
            path_ref: None,
            base_path: String::new(),
            summary: summary.to_owned(),
            description: summary.to_owned(),
            params: vec![],
            returns: String::new(),
            returns_doc: String::new(),
            deprecated: false,
            ignored: false,
            class_name: "UserController".to_owned(),
            package: "com.acme.controller".to_owned(),
            file: "/project/UserController.java".to_owned(),
            line: 10,
            column: 4,
        }
    }

    fn sample() -> Vec<Api> {
        vec![
            api("/api/user/detail", "GET", "查询用户详情", "detail"),
            api("/api/user/create", "POST", "创建用户", "create"),
            api("/api/order/list", "GET", "订单列表", "list"),
        ]
    }

    #[test]
    fn ranks_exact_path_first_then_prefix_then_contains() {
        let apis = sample();
        let hits = ranked(&apis, "/api/user/detail");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "/api/user/detail");

        let hits = ranked(&apis, "/api/user");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].path, "/api/user/create");
        assert_eq!(hits[1].path, "/api/user/detail");
    }

    #[test]
    fn matches_chinese_comment_and_names() {
        let apis = sample();
        let hits = ranked(&apis, "查询用户详情");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "/api/user/detail");

        let hits = ranked(&apis, "UserController");
        assert_eq!(hits.len(), 3);

        let hits = ranked(&apis, "create");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "/api/user/create");
    }

    #[test]
    fn multiple_terms_are_and_semantics() {
        let apis = sample();
        let hits = ranked(&apis, "用户 详情");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "/api/user/detail");

        let hits = ranked(&apis, "用户 订单");
        assert!(hits.is_empty(), "所有关键词都要命中");
    }

    #[test]
    fn empty_query_returns_everything() {
        let apis = sample();
        assert_eq!(ranked(&apis, "").len(), 3);
    }

    #[test]
    fn pick_item_shows_method_path_and_details() {
        let item = pick_item(&api("/api/user/detail", "GET", "查询用户详情", "detail"));
        assert_eq!(item.label, "GET  /api/user/detail");
        let description = item.description.expect("description");
        assert!(description.contains("查询用户详情"));
        assert!(description.contains("UserController#detail"));
        assert!(description.contains("com.acme.controller"));
    }

    #[test]
    fn pick_item_falls_back_to_description_when_summary_is_empty() {
        let mut a = api("/api/user/detail", "GET", "", "detail");
        a.description = "来自描述的注释".to_owned();
        let item = pick_item(&a);
        let description = item.description.expect("description");
        assert!(description.contains("来自描述的注释"));
    }

    #[test]
    fn key_is_stable_across_queries() {
        let apis = sample();
        let key = api_key(&apis[0]);
        let hits = ranked(&apis, "详情");
        assert_eq!(api_key(hits[0]), key);
    }
}
