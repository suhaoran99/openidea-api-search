# API Search 插件设计

日期：2026-12-24

## 目标

在 OpenIDEA 0.1.62 中提供比 Apipost Helper 更聚焦的能力：只保留**接口搜索**和**跳转到源码**。

## 已确认决策

- 入口：独立快捷键弹窗，默认 `Opt+Cmd+N`（`Meta+Alt+N`），可在 Settings › Keymap 修改
- 扫描器：复用 `iSaddam/OpenIdea-Apipost-Helper` 完整扫描器（Spring MVC / Kotlin / JAX-RS / OpenFeign）
- 工程：`/Users/suhaoran/projects/openidea-api-search`，插件 id `suhaoran.api-search`，名称 `API Search`
- 权限：仅 `project.read`
- 交付：产出 `.oiplugin`，先由用户自行安装验证

## 架构

- `src/scan.rs`：参考实现（MIT）的控制器解析器；额外支持 Swagger 3 `@Operation(summary/description)`，去掉依赖 Jar DTO 解析与手工接口字段
- `src/lib.rs`：注册命令 `search` 与对话框 event；处理页面 `scan`/`open` 消息
- `web/search.html`：单文件 popup 页面；请求扫描 → 本地过滤/高亮/键盘导航 → 发送跳转
- `plugin.toml`：命令、`Meta+Alt+N` 快捷键、`[[contributes.dialogs]] popup = true`

## 数据流

1. 用户按 `Meta+Alt+N` → `run_command("search")` → `host::reveal_view("search")`
2. 弹窗加载完成立即发送 `{op:"scan"}`
3. 插件 `scan_project` 扫描项目 → 返回 `kinds:[{method,path,altPaths,name,controller,pkg,summary,description,file,line,column}]`
4. 页面按空格分词 AND 过滤；字段覆盖完整路径、Javadoc/Swagger 中文注释、Controller/方法/包名
5. 选中后页面发送 `{op:"open", file, line, column}` 并关闭弹窗；插件 `host::open_location` 跳源码

## 错误处理

- 未打开项目 / 扫描失败：页面显示错误和「重试」
- 无结果：显示「没有匹配的接口」
- 输入法组合输入时 Enter/方向键不触发跳转
- 弹窗关闭后向页面回消息失败忽略

## 验证

- `cargo test`（过滤/扫描核心单测）
- `openidea-plugin check .` 校验 manifest/包
- `openidea-plugin build .`、`openidea-plugin pack .` 产出 `.oiplugin`
- 用户在 OpenIDEA 中安装后手动验证快捷键、中文注释搜索、全路径搜索与跳转
