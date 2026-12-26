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
2. 按 `Cmd + Shift + /`（macOS）或 `Ctrl + Alt + /`（Windows / Linux）打开搜索弹窗
3. 输入完整路径、路径片段或中文注释
4. 用 `↑` / `↓` 选择结果，按 `Enter` 或点击结果跳到 Controller 方法声明

快捷键可以在 **Settings › Keymap** 中修改，命令名是 `API Search: 搜索接口`。

弹窗支持中文输入法组合输入，不会在选词时误触发 Enter 或方向键；按 `Esc` 或点击弹窗外部关闭。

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
