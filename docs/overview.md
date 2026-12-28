# API Search

按接口路径或中文注释搜接口，回车直接跳到 Spring Controller 源码。

API Search 把当前项目里的接口路径、注释摘要、Controller / 方法 / 包名放进一个即时弹窗。不用翻接口文档，也不用全局搜索 Controller 名称。

## 能搜什么

| 想找的 | 输入示例 |
| --- | --- |
| 接口完整路径 | `/api/user/detail` |
| 路径片段 | `user` |
| 中文注释 | `查询用户详情` |
| Controller + 方法 | `UserController list` |
| 组合关键词 | `用户 列表`（全部命中） |

- 输入即过滤，命中关键字高亮，不区分大小写
- 支持类级 `@RequestMapping` 与方法级 mapping 拼接的完整路径，多路径别名会逐个展开
- 识别 Javadoc、`//` 单行注释、Swagger 2 `@ApiOperation`、Swagger 3 / SpringDoc `@Operation`
- 结果优先展示路径精确匹配，其次路径前缀、路径包含、注释包含、Controller / 方法名匹配
- 扫描范围：Spring MVC 为主，复用 Apipost Helper 扫描器，支持 Kotlin、JAX-RS、OpenFeign
- 会记住上次搜索；再次打开直接显示上次结果，并在源码变化时重新扫描

## 怎么用

1. 在 OpenIDEA 打开包含 Spring Controller 的项目
2. 选择一个入口：
   - **搜索弹窗**：`⌘⌃/`（macOS）或 Tools 菜单 → `API Search: 搜索接口`。即时弹窗里输入完整路径、路径片段或中文注释，命中关键字高亮，`↑` / `↓` 选择，`Enter` 跳到 Controller 方法声明
   - **快速选择**（推荐 Windows 用户）：`Ctrl + Alt + /`（Windows / Linux）或 Tools 菜单 → `API Search 快速: 原生快速选择`。IDE 原生 QuickPick，打开即列出全部接口，直接输入即可过滤（模糊匹配），`Enter` 跳转

两个入口共用同一套扫描结果，数据一致。Windows 上弹窗（WebviewWindow）存在宿主键盘焦点问题，弹出后可能无法直接输入，请优先使用「快速选择」入口。

快捷键可以在 **Settings › Keymap** 中修改，命令名分别是 `API Search: 搜索接口` 与 `API Search 快速: 原生快速选择`。若你的键位方案把默认键占用了（如 macOS Visual Studio 方案占用 `⌘⌃/`），插件默认绑定会让位，在 Keymap 里手动绑定即可。

弹窗支持中文输入法组合输入，不会在选词时误触发 Enter 或方向键；按 `Esc` 或点击弹窗外部关闭。

## Search Everywhere 的「Endpoints」标签

插件同时把扫描到的全部接口接入 IDE 的 **Search Everywhere › Endpoints** 标签（以及 HTTP client 的接口补全）：双击 `Shift` 搜索时切到 Endpoints 标签即可按路径、Handler（如 `UserController#get`）过滤，`Enter` 跳到声明处。路径匹配与排序由 IDE 完成，支持输入方法前缀（如 `POST /api/user`）按 HTTP 方法过滤。

Java / Kotlin 的 Spring 接口此前不在该标签中（IDE 内置仅覆盖其他语言框架），本插件补齐了这一数据源；文件变化时 IDE 会自动重新拉取。

## 轻量、权限少

API Search 只做接口搜索和源码跳转，不提供 HTTP 调试、接口导出或请求 / 响应模型展示。

插件只申请三个低风险能力：

- `project.read`：读取项目里的 Java / Kotlin Controller 源码
- `storage`：保存上次搜索关键字和扫描缓存
- `editor.read`：判断是否有未保存的 Java / Kotlin 文件，避免显示过期结果

不声明网络、剪贴板或项目写入权限。

## 说明

- 仅索引方法级注释；类上的 Javadoc 暂不参与搜索
- 完整路径由映射注解拼接，不包含 `server.servlet.context-path` 等运行期前缀
- 标记了 `@ApiIgnore` / `@Hidden` 的接口不会出现在结果中
- 扫描上限为 4000 个 Controller 文件

适用于 OpenIDEA 0.1.62+（插件 API 1.25）。
