# API Search for OpenIDEA

一个只做 **接口搜索 + 源码跳转** 的 OpenIDEA 精简插件，参考 IntelliJ **Apipost-Helper 2.0** 和 `OpenIdea-Apipost-Helper` 的接口扫描能力，去掉同步、HTTP 调试、手动接口、导出等外围功能。

按下快捷键弹出搜索框，输入 **接口完整路径 / 中文注释 / Controller 类名 / 方法名**，回车直接跳到 Controller 方法声明位置。

## 更新内容（0.1.3）

- **新增「原生搜索」入口**（`API Search: 搜索接口`，默认 `Ctrl+Alt+/` / macOS `⌘⌃/`）：
  使用宿主的 `ui.pick-search`（插件 API 1.26，需要 OpenIDEA 0.1.63+）。
  单层弹窗——打开即是「列表 + 过滤框」，输入即过滤、`↑↓` 选择、`Enter` 跳转；
  Windows 上打开即可直接打字。
- **保留「网页搜索」入口**（`API Search (网页): 富样式搜索`，默认 `Ctrl+Alt+G` / macOS `⌘⌥G`）：
  自绘弹窗——胶囊 method 徽标、驼峰模糊匹配、命中词高亮、单行 `路径#注释（Controller#方法）`、
  记住上次关键字、可拖拽调整尺寸并记忆。
  Windows 上宿主 WebView 不自动获取键盘焦点，打开后需先点一下输入框。
- **移除** Search Everywhere 的「API」分类，只剩上述两个弹窗入口。
- **最低要求**提升到 OpenIDEA **0.1.63+**（插件 API **1.26**）。
- **修复快捷键冲突**：`Ctrl+Alt+J` 在 IntelliJ / Eclipse / ReSharper 键位方案里是
  `code.surroundWithLiveTemplate`，会被宿主静默丢弃，网页入口改用 `Ctrl+Alt+G`。
- 网页弹窗不再使用 `popup` 样式（popup 会在 IDE 窗口失焦时自动关闭）。

## 为什么需要原生搜索入口

网页弹窗（`[[contributes.dialogs]]` + `web/search.html`）能画出胶囊徽标、命中高亮、单行结果，
但它在 Windows 上有一个**宿主级**缺陷：**打开后直接打字收不到**，必须先用鼠标点一下输入框。

实测定位（OpenIDEA 0.1.63 / 0.1.64，WebView2）：

- 弹窗打开后立即按键，输入框收不到任何字符；点一下输入框后恢复正常。
- 在页面里插探针记录：`keydown` 一次都没收到（`keys=[]`）、`document.hasFocus() === false`、
  从未收到 `focus` 事件 —— 按键**根本没有进入沙箱 iframe 的文档**，不是「input 失焦」。
- 插件侧的三层兜底（`autofocus` 属性、多次 `input.focus()` 重试、`window` 级 keydown 重定向）
  全部无效，因为它们的前提都是「按键先到达页面」。
- 宿主自己的兜底也拦不到：`frame-bridge.js` 中「无焦点时把按键转给 `[autofocus]` 字段」的监听器
  同样依赖 keydown 到达页面；`WebView.tsx` 里对 iframe 的 `f.focus()` 只聚焦到 iframe 容器，
  在 WebView2 + `sandbox="allow-scripts"` 的 opaque origin 下并没有把键盘焦点交给内层文档。
- 因此这不是插件能修的，只能等宿主修；0.1.63 与 0.1.64 的 `WebView.tsx`、`frame-bridge.js`
  在这一点上没有变化。

为什么不用 `ui.input` + `ui.pick`：那是**两层**弹窗（先在输入框敲字、确定，再在列表里选一次）。
API 1.26 新增的 `ui.pick-search` 是**宿主原生的单层搜索弹窗**：打开即是「列表 + 过滤框」，
键盘焦点、IME、上下键、主题都由宿主负责，所以 Windows 上**打开即可打字**。
这就是原生搜索入口存在的原因。

代价与取舍：

- 原生弹窗的行只有纯文本 `label` + 灰色 `description`，不能自绘胶囊徽标 / 命中高亮；
  宽度固定 420（宿主写死，插件 API 没有尺寸参数）。
- 所以保留两个入口：**原生**作为默认入口（Windows 上可用），**网页**保留富样式
  （macOS 等焦点正常的平台，或想要徽标与高亮时用）。

## 功能

- **双入口，两个快捷键**：
  - **原生搜索**（默认）：`⌘⌃/`（macOS）/ `Ctrl + Alt + /`（Windows / Linux）。
    IDE 原生单层搜索弹窗 —— 打开即是「列表 + 过滤框」，输入即过滤，Windows 上**打开即可打字**。
    命令：`API Search: 搜索接口`
  - **网页搜索**（富样式）：`⌘⌥G`（macOS）/ `Ctrl + Alt + G`（Windows / Linux）。
    插件自绘的网页弹窗 —— 胶囊徽标、驼峰模糊匹配、关键字高亮。
    代价：Windows 上宿主不给 WebView 键盘焦点，需先点一下输入框。
    命令：`API Search (网页): 富样式搜索`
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

- OpenIDEA **0.1.63+**（插件 API **1.26**）

> 原生单层搜索弹窗用的是 `ui.pick-search`，API 1.26 才有（1.25 只有静态 `pick`，
> 必须配 `ui.input` 才是两层弹窗）。
- 插件 id：`suhaoran.api-search`
- 扫描范围：Spring MVC / Kotlin / JAX-RS / OpenFeign（复用 `OpenIdea-Apipost-Helper` 的扫描器）

## 安装

### 从插件包安装

1. 打开 OpenIDEA → **Settings › Plugins**
2. 右上角齿轮菜单 → **Install Plugin from Package File…**
3. 选择 `dist/suhaoran.api-search-0.1.3.oiplugin`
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
openidea-plugin pack . --out dist/suhaoran.api-search-0.1.3.oiplugin
```


## 使用

1. 在 OpenIDEA 中打开一个包含 Spring Controller 的项目
2. 按 `⌘⌃/`（macOS）或 `Ctrl+Alt+/`（Windows / Linux）打开原生搜索弹窗
   （想要徽标与高亮样式则用 `⌘⌥G` / `Ctrl+Alt+G` 的网页搜索）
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
- 插件默认键位：`⌘⌃/` / `Ctrl+Alt+/` → `API Search: 搜索接口`（原生），`⌘⌥G` / `Ctrl+Alt+G` → `API Search (网页): 富样式搜索`（网页）。若 Keymap 中已有同名动作的自定义绑定，会覆盖插件默认值，需在 Keymap 中删除旧绑定，或直接给这两个命令重新绑定
- 插件默认键位的优先级低于用户 preset：**preset 占用同一个键时，宿主要静默丢弃插件的绑定，不弹冲突提示**，该快捷键就会失效（例如 `Ctrl+Alt+J` 在 IntelliJ / Eclipse / ReSharper 方案里是 `code.surroundWithLiveTemplate`，故网页通道未用该键）。遇到快捷键无效时，先到 **Settings › Keymap** 搜 `API Search` 确认绑定是否还在，或直接给命令重新绑定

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
