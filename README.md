# API Search for OpenIDEA

一个只做 **接口搜索 + 源码跳转** 的 OpenIDEA 精简插件，参考 IntelliJ **Apipost-Helper 2.0** 和 `OpenIdea-Apipost-Helper` 的接口扫描能力，去掉同步、HTTP 调试、手动接口、导出等外围功能。

按下快捷键弹出搜索框，输入 **接口完整路径 / 中文注释 / Controller 类名 / 方法名**，回车直接跳到 Controller 方法声明位置。

## 功能

- **双入口**：
  - **搜索弹窗**：`⌘⌃/`（macOS）/ `Ctrl + Alt + J`（Windows 备用），完整路径 / 片段 / 中文注释即时搜索，Enter 跳转
  - **快速选择**：`Ctrl + Alt + /`（Windows / Linux 主入口），IDE 原生 QuickPick，打开即列全量接口，输入即过滤
- **Search Everywhere › Endpoints 标签**：接口同时接入 IDE 全局搜索的 Endpoints 标签，双击 `Shift` 切到该标签按路径 / Handler 过滤，Enter 跳转
- **按接口完整路径搜索**：类级 `@RequestMapping` + 方法级 `@GetMapping` / `@PostMapping` / `@PutMapping` / `@DeleteMapping` / `@PatchMapping` / `@RequestMapping` 拼接后的完整路径，支持一个方法声明多个路径
- **按中文注释搜索**：
  - 方法 Javadoc：`/** 查询用户详情 */`
  - 紧贴注解/方法的 `//` 单行注释：`// 查询用户详情`
  - Swagger 2：`@ApiOperation(value = "…", notes = "…")`
  - Swagger 3 / SpringDoc：`@Operation(summary = "…", description = "…")`
- **按 Controller / 方法 / 包名搜索**
- **多关键词 AND 搜索**：空格分隔，所有关键词都命中才显示
- **实时过滤与关键字高亮**：不区分大小写，结果按路径相关度排序
- **记住上次搜索**：每次打开弹窗自动回填上次关键字并全选，列表默认展示上次的搜索结果
- **扫描结果缓存**：按项目 generation 与相关设置缓存扫描结果，再次打开秒开；有未保存的 Java/Kotlin 文件或磁盘文件变化时自动重扫
- **键盘与鼠标操作**：
  - `↑` / `↓` 选择结果
  - `Enter` 跳到源码声明位置并关闭弹窗
  - 鼠标点击结果同样跳转
  - `Esc` 或点击弹窗外部关闭
- **中文输入法友好**：IME 组合输入期间不会误触发 Enter / 方向键
- **最小权限**：只申请 `project.read`、`storage`、`editor.read` 三个 Low risk 能力；无网络、无剪贴板、无 `project.write`；storage 只用来存上次搜索与扫描缓存

## 兼容性

- OpenIDEA **0.1.62+**（插件 API 1.25）
- 插件 id：`suhaoran.api-search`
- 扫描范围：Spring MVC / Kotlin / JAX-RS / OpenFeign（复用 `OpenIdea-Apipost-Helper` 的扫描器）

## 安装

### 从插件包安装

1. 打开 OpenIDEA → **Settings › Plugins**
2. 右上角齿轮菜单 → **Install Plugin from Package File…**
3. 选择 `dist/suhaoran.api-search-0.1.2.oiplugin`
4. 未签名包会提示，确认继续即可

### 从源码构建

需要 Rust 工具链（`rustup`）和 `wasm32-wasip2` target，以及 `openidea-plugin` 命令行工具：

```sh
rustup target add wasm32-wasip2
cargo install --locked --git https://github.com/l0ng-ai/openidea ide-host --bin openidea-plugin

cd openidea-api-search
cargo test
openidea-plugin build .
openidea-plugin check .
openidea-plugin pack . --out dist/suhaoran.api-search-0.1.2.oiplugin
```


## 使用

1. 在 OpenIDEA 中打开一个包含 Spring Controller 的项目
2. 按 `Cmd+Shift+/`（Windows/Linux：`Ctrl+Alt+/`）
3. 在弹窗输入：
   - 完整路径：`/api/user/detail`
   - 路径片段：`user`
   - 中文注释：`查询用户详情`
   - Controller#方法：`UserController list`
   - 组合关键词：`用户 列表`（所有关键词都需命中）
4. `↑` / `↓` 选择，`Enter` 或鼠标点击跳转到 Controller 方法声明位置

弹窗打开时先用上次搜索关键字回填输入框并展示过滤结果；扫描结果有持久缓存，文件变化或存在未保存的 Java/Kotlin 编辑器时会重新扫描，保证结果反映最新源码。首次扫描（无缓存）可能需要短暂等待。

## 搜索匹配规则

结果行显示：

```text
GET   /api/user/detail
      查询用户详情                          UserController#detail
```

匹配字段：

- 接口完整路径及多路径别名
- 接口摘要 / 注释 / 描述（Javadoc、`//` 注释、`@ApiOperation`、`@Operation`）
- Controller 类名、方法名、包名

多个关键词以空格拆分，采用 AND 语义；关键词不区分大小写。排序优先级：

1. 完整路径精确匹配
2. 路径前缀匹配
3. 路径包含匹配
4. 注释包含匹配
5. Controller / 方法名匹配
6. 其他字段匹配

## 权限说明

| 能力 | 级别 | 用途 |
| --- | --- | --- |
| `project.read` | 必需（低风险） | 扫描项目中的 Java/Kotlin Controller 源码，读取路径与注释 |
| `storage` | 必需（低风险） | 保存上次搜索关键字与扫描结果缓存 |
| `editor.read` | 必需（低风险） | 读取已打开编辑器列表，判断是否存在未保存的 Java/Kotlin 修改，决定是否跳过扫描缓存 |

插件不声明 `net:*`、`project.write`、`clipboard`、`process:*` 等能力。

## 已知限制

- 仅提取**方法级**注释；Controller 类上的 Javadoc 类注释目前不参与搜索
- 接口完整路径由 `@RequestMapping` / 映射注解拼接得到，不读取 `server.servlet.context-path` 等运行期容器前缀
- 扫描上限为 4000 个 Controller 文件，超出会被截断
- 不解析依赖 Jar 中的 DTO，也不展示请求/响应模型（精简版不包含该功能）
- `@ApiIgnore` / `@Hidden` 标记的接口不会出现在结果中
- 0.1.0 的旧默认快捷键是 `Opt+Cmd+N` / `Ctrl+Alt+N`；若 Keymap 中仍保留旧绑定或自定义绑定，它会覆盖 0.1.1 的新默认快捷键 `Cmd+Shift+/` / `Ctrl+Alt+/`；需在 Keymap 中删除旧绑定，或直接给 `API Search: 搜索接口` 单独绑定快捷键

## 目录结构

```text
src/lib.rs          插件入口：命令、弹窗消息处理、源码跳转
src/scan.rs         接口扫描器（来自 Apipost Helper，MIT）
web/search.html     弹窗页面：搜索过滤、高亮、键盘操作
plugin.toml         清单：命令、快捷键、弹窗、权限
Cargo.toml          Rust 工程与 SDK 依赖
```

## 许可证与来源

- 插件自身：**MIT**，见 `LICENSE`
- 扫描器复用 [OpenIdea-Apipost-Helper](https://github.com/iSaddam/OpenIdea-Apipost-Helper)（MIT，Copyright © 2026 iSaddam），保留原版权声明
- OpenIDEA plugin SDK 以 Apache License 2.0 许可随包分发，完整文本见 `COPYING`，来源说明见 `NOTICE`
