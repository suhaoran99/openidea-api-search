// SPDX-License-Identifier: MIT
// 扫描器基于 OpenIdea-Apipost-Helper（MIT，Copyright (c) 2026 iSaddam）修改，见 LICENSE/NOTICE。
//! 轻量 Spring MVC 源码扫描：不依赖编译器，靠字符级解析拿到接口清单。
//! 之所以自己做而不是调 IDE 语义接口，是因为接口树要在后台事件里跑，
//! 不能弹窗、也不能依赖语言服务器是否就绪。

use std::collections::{HashMap, HashSet};

use openidea_plugin::{Error, Project, Task, TextQuery, host};
use serde::{Deserialize, Serialize};

/// 参数来源，决定上传到 Apipost 的哪个字段。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamKind {
    Path,
    Query,
    Body,
    Header,
    Cookie,
    Form,
    /// `@RequestPart`：文件或表单片段，走 multipart。
    Part,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub kind: ParamKind,
    pub required: bool,
    pub description: String,
    /// 参数在源码里的顺序，生成表单时保持与签名一致。
    pub order: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Api {
    pub name: String,
    pub method: String,
    pub path: String,
    /// 同一方法声明的其他路径（`@GetMapping({"a", "b"})`）。
    /// 主路径单独放 `path`，避免上传时重复生成接口。
    /// 目前只用于界面提示，保留完整信息便于后续按需上传。
    #[allow(dead_code)]
    pub alt_paths: Vec<String>,
    /// 路径写成了常量引用（`ApiPaths.USER`）时记录引用名，
    /// 等常量表收集齐后再回填到 `path`。
    pub path_ref: Option<String>,
    /// 类级 `@RequestMapping` 基路径，常量回填时用它拼出完整路径。
    pub base_path: String,
    pub summary: String,
    pub description: String,
    pub params: Vec<Param>,
    pub returns: String,
    /// Javadoc `@return` 的文字说明，和 `returns`（类型）分开存。
    pub returns_doc: String,
    /// `@Deprecated` 或 Javadoc `@deprecated`，上传时可标记为废弃。
    pub deprecated: bool,
    /// 类或方法上带忽略标记（`@ApiIgnore` / `@Hidden`）。
    pub ignored: bool,
    pub class_name: String,
    pub package: String,
    pub file: String,
    /// 0 基行号，跳转时直接交给 host。
    pub line: u32,
    pub column: u32,
}

/// 手工接口：官方允许在树里手工添加接口，这里用同样的方式保存到插件存储。
#[derive(Clone, Debug)]
pub struct ManualApi {
    /// 稳定 id，目录和接口都靠它挂父子关系。
    pub id: String,
    /// `0` 表示根目录，其余是父目录 id。
    pub parent: String,
    /// 目录节点不参与调试和上传，只用于组织手工接口。
    pub folder: bool,
    /// 同一目录下按该值排序，新建接口排在末尾。
    pub sort: u64,
    pub name: String,
    pub method: String,
    pub path: String,
    pub description: String,
}

/// 手工接口在树中的类名标记，用来把它和扫描出来的接口区分开。
pub const MANUAL_CLASS: &str = "(手工接口)";

impl ManualApi {
    pub fn is_api(&self) -> bool {
        !self.folder
    }

    /// 手工接口没有源码位置，定位信息填 0，跳源码时会被跳过。
    pub fn to_api(&self) -> Api {
        Api {
            name: self.name.clone(),
            method: self.method.clone(),
            path: self.path.clone(),
            alt_paths: Vec::new(),
            path_ref: None,
            base_path: String::new(),
            summary: self.name.clone(),
            description: self.description.clone(),
            params: Vec::new(),
            returns: String::new(),
            returns_doc: String::new(),
            deprecated: false,
            ignored: false,
            class_name: MANUAL_CLASS.into(),
            package: MANUAL_CLASS.into(),
            file: String::new(),
            line: 0,
            column: 0,
        }
    }
}

impl Api {
    /// 上传到 Apipost 的接口名：优先用注释首行，否则用方法名。
    pub fn display_name(&self) -> String {
        if self.summary.is_empty() {
            self.name.clone()
        } else {
            self.summary.clone()
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub ty: String,
    pub doc: String,
    /// `@NotNull` / `@NotBlank` / `@Schema(requiredMode = REQUIRED)`。
    pub required: bool,
    /// `@Deprecated` 字段不进入示例请求体。
    pub deprecated: bool,
}

impl Field {
    /// 示例请求体只收“像数据”的字段。控制器里被 `@Autowired` 注入的
    /// service/mapper 也会被 class_fields 扫到，但它们不是请求数据。
    pub fn is_data(&self) -> bool {
        const NOT_DATA: [&str; 12] = [
            "Service",
            "Mapper",
            "Repository",
            "Manager",
            "Handler",
            "Util",
            "Utils",
            "Config",
            "Properties",
            "Client",
            "Dao",
            "Controller",
        ];
        let base = self
            .ty
            .trim_end_matches('>')
            .rsplit('<')
            .next()
            .unwrap_or(&self.ty);
        !NOT_DATA.iter().any(|s| base.ends_with(s))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ClassInfo {
    pub name: String,
    pub package: String,
    pub doc: String,
    pub fields: Vec<Field>,
    /// 直接父类名，用来补全分页基类里的字段。
    pub parent: Option<String>,
    /// Controller 实现接口时需要保留 implements 的接口名，字段继承仍只看 parent。
    pub interfaces: Vec<String>,
    pub base_path: String,
    pub methods: Vec<Api>,
    pub method_names: HashSet<String>,
    pub controller: bool,
    pub is_interface: bool,
    /// 类级忽略标记，继承到方法上。
    #[allow(dead_code)]
    pub ignored: bool,
    /// 是否来自依赖 Jar 的 class 解析，缺省字段与源码类区分。
    #[allow(dead_code)]
    pub from_jar: bool,
}

/// 扫描一个文件，返回其中的接口与类字段信息。
pub fn scan_text(file: &str, text: &str) -> (Vec<Api>, Vec<ClassInfo>) {
    scan_text_with(file, text, &HashMap::new())
}

/// 带常量表的扫描：增量扫描时复用已收集的路径常量。
pub fn scan_text_with(
    file: &str,
    text: &str,
    constants: &HashMap<String, String>,
) -> (Vec<Api>, Vec<ClassInfo>) {
    let mappings = custom_mappings();
    let src = Src::new_with_lang(text, file.ends_with(".kt"));
    let package = src.package_name();
    let mut apis = Vec::new();
    let mut classes = Vec::new();
    src.walk_top(
        &package,
        file,
        constants,
        &mappings,
        &mut apis,
        &mut classes,
    );
    (apis, classes)
}

/// 每行 `自定义注解=Spring注解`；只接受已知 Spring 映射，避免误把无关注解当路由。
fn custom_mappings() -> HashMap<String, String> {
    let mut result = HashMap::new();
    for line in host::setting_string("annotationMappings")
        .unwrap_or_default()
        .lines()
    {
        let Some((source, target)) = line.split_once('=') else {
            continue;
        };
        let source = source.trim().trim_start_matches('@');
        let target = target
            .trim()
            .trim_start_matches('@')
            .rsplit('.')
            .next()
            .unwrap_or("");
        if !source.is_empty()
            && (is_mapping_annotation(target) || matches!(target, "Controller" | "RestController"))
        {
            result.insert(
                source.rsplit('.').next().unwrap_or(source).to_string(),
                target.to_string(),
            );
        }
    }
    result
}

fn mapped_annotations(anns: &[Ann], mappings: &HashMap<String, String>) -> Vec<Ann> {
    anns.iter()
        .map(|ann| Ann {
            name: mappings
                .get(&ann.name)
                .cloned()
                .unwrap_or_else(|| ann.name.clone()),
            args: ann.args.clone(),
            start: ann.start,
        })
        .collect()
}

/// 路径常量表：`类名.常量名` → 字符串字面量。
/// 官方插件支持 `@GetMapping(ApiPaths.USER)`，不解析常量就会把这类接口丢掉。
pub fn scan_constants(text: &str) -> HashMap<String, String> {
    let src = Src::new(text);
    src.constants()
}

struct Ann {
    name: String,
    /// 括号内的原始文本（没有参数时为 None）。
    args: Option<String>,
    start: usize,
}

struct Src {
    c: Vec<char>,
    /// 注释和字符串内容被替换成空格，用于找括号和关键字。
    m: Vec<char>,
    /// Kotlin 与 Java 的字段/函数语法不同，解析时按文件后缀切换。
    kotlin: bool,
}

impl Src {
    fn new(text: &str) -> Self {
        Self::new_with_lang(text, false)
    }

    fn new_with_lang(text: &str, kotlin: bool) -> Self {
        let c: Vec<char> = text.chars().collect();
        let mut m = c.clone();
        let n = c.len();
        let mut i = 0;
        while i < n {
            // 行注释
            if c[i] == '/' && i + 1 < n && c[i + 1] == '/' {
                while i < n && c[i] != '\n' {
                    m[i] = ' ';
                    i += 1;
                }
                continue;
            }
            // 块注释
            if c[i] == '/' && i + 1 < n && c[i + 1] == '*' {
                while i < n {
                    let done = c[i] == '*' && i + 1 < n && c[i + 1] == '/';
                    if c[i] != '\n' {
                        m[i] = ' ';
                    }
                    i += 1;
                    if done {
                        if i < n {
                            m[i] = ' ';
                        }
                        i += 1;
                        break;
                    }
                }
                continue;
            }
            // 字符串：保留引号，内容替换成空格，避免把路径里的括号当结构
            if c[i] == '"' {
                i += 1;
                while i < n {
                    if c[i] == '\\' {
                        m[i] = ' ';
                        i += 1;
                        if i < n {
                            m[i] = ' ';
                            i += 1;
                        }
                        continue;
                    }
                    if c[i] == '"' {
                        i += 1;
                        break;
                    }
                    if c[i] != '\n' {
                        m[i] = ' ';
                    }
                    i += 1;
                }
                continue;
            }
            // 字符字面量
            if c[i] == '\'' {
                i += 1;
                while i < n {
                    if c[i] == '\\' {
                        i += 2;
                        continue;
                    }
                    if c[i] == '\'' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            i += 1;
        }
        Self { c, m, kotlin }
    }

    fn text(&self, a: usize, b: usize) -> String {
        self.c[a.min(self.c.len())..b.min(self.c.len())]
            .iter()
            .collect()
    }

    fn at(&self, i: usize, pat: &str) -> bool {
        let p: Vec<char> = pat.chars().collect();
        if i + p.len() > self.m.len() {
            return false;
        }
        p.iter().enumerate().all(|(k, ch)| self.m[i + k] == *ch)
    }

    fn find(&self, pat: &str, from: usize) -> Option<usize> {
        let p: Vec<char> = pat.chars().collect();
        if p.is_empty() || from >= self.m.len() {
            return None;
        }
        (from..=self.m.len().saturating_sub(p.len()))
            .find(|&i| p.iter().enumerate().all(|(k, ch)| self.m[i + k] == *ch))
    }

    fn skip_ws(&self, mut i: usize) -> usize {
        while i < self.m.len() && self.m[i].is_whitespace() {
            i += 1;
        }
        i
    }

    fn ident_at(&self, i: usize) -> Option<(String, usize)> {
        if i >= self.m.len() || !is_ident_start(self.m[i]) {
            return None;
        }
        let mut j = i + 1;
        while j < self.m.len() && is_ident_part(self.m[j]) {
            j += 1;
        }
        Some((self.text(i, j), j))
    }

    fn word_at(&self, i: usize) -> Option<(String, usize)> {
        let (w, j) = self.ident_at(i)?;
        if j < self.m.len() && (self.m[j] == '"' || self.m[j] == '\'') {
            return None;
        }
        Some((w, j))
    }

    /// i 指向开括号，返回配对的闭括号位置。
    fn match_close(&self, i: usize) -> Option<usize> {
        let open = *self.m.get(i)?;
        let close = match open {
            '(' => ')',
            '{' => '}',
            '[' => ']',
            '<' => '>',
            _ => return None,
        };
        let mut depth = 0i32;
        for j in i..self.m.len() {
            let ch = self.m[j];
            if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
        }
        None
    }

    fn line_col(&self, i: usize) -> (u32, u32) {
        let mut line = 0u32;
        let mut col = 0u32;
        for k in 0..i.min(self.m.len()) {
            if self.m[k] == '\n' {
                line += 1;
                col = 0;
            } else {
                col += 1;
            }
        }
        (line, col)
    }

    fn package_name(&self) -> String {
        if let Some(p) = self.find("package", 0) {
            let after = self.skip_ws(p + "package".len());
            // Kotlin 包声明以换行结束，没有分号
            let end = if self.kotlin {
                self.find("\n", after).unwrap_or(after)
            } else {
                self.find(";", after).unwrap_or(after)
            };
            return self.text(after, end).trim().to_string();
        }
        String::new()
    }

    /// 收集 `static final String 名 = "值"` 形式的常量。
    /// 只取字符串字面量，键为 `类名.常量名` 和 `常量名`，够覆盖
    /// `@GetMapping(ApiPaths.USER)` 这种引用。
    fn constants(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let mut i = 0;
        let mut class_name = String::new();
        while i < self.m.len() {
            i = self.skip_ws(i);
            if i >= self.m.len() {
                break;
            }
            if self.m[i] == '@' {
                i = self.annotation_at(i).map(|(_, _, e)| e).unwrap_or(i + 1);
                continue;
            }
            let Some((w, j)) = self.word_at(i) else {
                i += 1;
                continue;
            };
            if matches!(
                w.as_str(),
                "class" | "interface" | "enum" | "record" | "object"
            ) {
                class_name = self
                    .ident_at(self.skip_ws(j))
                    .map(|(n, _)| n)
                    .unwrap_or_default();
                i = j;
                continue;
            }
            // Kotlin 常量写成 `const val USER = "/user"`，没有 String 类型关键字
            if self.kotlin && matches!(w.as_str(), "const" | "val") {
                let mut k = self.skip_ws(j);
                let mut name = String::new();
                while k < self.m.len() {
                    let Some((id, next)) = self.ident_at(k) else {
                        break;
                    };
                    if id == "=" {
                        if let Some(v) = self.string_at(self.skip_ws(next)) {
                            if !name.is_empty() {
                                if !class_name.is_empty() {
                                    out.insert(format!("{class_name}.{name}"), v.clone());
                                }
                                out.insert(name, v);
                            }
                        }
                        k = next;
                        break;
                    }
                    name = id;
                    k = self.skip_ws(next);
                }
                i = k;
                continue;
            }
            if w == "String" {
                let mut k = self.skip_ws(j);
                let mut name = String::new();
                while k < self.m.len() {
                    let Some((id, next)) = self.ident_at(k) else {
                        break;
                    };
                    if id == "=" {
                        if let Some(v) = self.string_at(self.skip_ws(next)) {
                            if !name.is_empty() {
                                if !class_name.is_empty() {
                                    out.insert(format!("{class_name}.{name}"), v.clone());
                                }
                                out.insert(name.clone(), v);
                            }
                        }
                        k = next;
                        break;
                    }
                    name = id;
                    k = self.skip_ws(next);
                }
                i = k;
                continue;
            }
            i = j;
        }
        out
    }

    /// 位置 i 处（应是字符串字面量的左引号）的字符串内容。
    fn string_at(&self, i: usize) -> Option<String> {
        if self.m.get(i) != Some(&'"') {
            return None;
        }
        let mut out = String::new();
        let mut j = i + 1;
        while j < self.c.len() {
            let ch = self.c[j];
            if ch == '\\' {
                out.push(ch);
                j += 1;
                if j < self.c.len() {
                    out.push(self.c[j]);
                    j += 1;
                }
                continue;
            }
            if ch == '"' {
                return Some(out);
            }
            out.push(ch);
            j += 1;
        }
        None
    }

    /// 类名之后、类体之前如果跟着 `extends Xxx`，返回 Xxx（去掉泛型）。
    fn parent_of(&self, from: usize) -> Option<String> {
        let mut j = from;
        // 只看到第一个 `{` 为止，避免把类体里的 extends 误当父类
        let brace = self.find("{", j)?;
        while j < brace {
            if let Some((w, k)) = self.word_at(j) {
                if w == "extends" {
                    let (name, end) = self.ident_at(self.skip_ws(k))?;
                    // 跳过泛型参数和剩余限定名
                    let mut e = end;
                    while e < brace && (self.m[e] == '.' || self.m[e] == '<') {
                        if self.m[e] == '.' {
                            if let Some((seg, ne)) = self.ident_at(e + 1) {
                                let _ = seg;
                                e = ne;
                            } else {
                                break;
                            }
                        } else {
                            e = self.match_close(e).map(|c| c + 1).unwrap_or(e + 1);
                        }
                    }
                    return Some(name);
                }
                j = k;
            } else {
                j += 1;
            }
        }
        None
    }

    /// 仅取声明头部的 implements / 接口 extends，避免把方法体里的标识符当父接口。
    fn interfaces_of(&self, from: usize, is_interface: bool) -> Vec<String> {
        let Some(brace) = self.find("{", from) else {
            return Vec::new();
        };
        let head = self.text(from, brace);
        let marker = if is_interface {
            "extends"
        } else {
            "implements"
        };
        let Some((_, tail)) = head.split_once(marker) else {
            return Vec::new();
        };
        split_top(tail, ',')
            .into_iter()
            .map(|part| part.split('<').next().unwrap_or("").trim().to_string())
            .filter(|part| !part.is_empty())
            .collect()
    }

    /// 解析 `@Foo(...)`，返回注解名（去掉包名）、参数文本和结束位置。
    fn annotation_at(&self, i: usize) -> Option<(String, Option<String>, usize)> {
        if self.m.get(i) != Some(&'@') {
            return None;
        }
        let (mut name, mut j) = self.ident_at(i + 1)?;
        while j < self.m.len() && self.m[j] == '.' {
            let (seg, k) = self.ident_at(j + 1)?;
            name = seg;
            j = k;
        }
        let k = self.skip_ws(j);
        if self.m.get(k) == Some(&'(') {
            let close = self.match_close(k)?;
            return Some((name, Some(self.text(k + 1, close)), close + 1));
        }
        Some((name, None, j))
    }

    /// 从位置 i 往前找紧邻的 JavaDoc。
    fn doc_before(&self, i: usize) -> String {
        let mut k = i;
        while k > 0 && self.c[k - 1].is_whitespace() {
            k -= 1;
        }
        if k >= 2 && self.c[k - 1] == '/' && self.c[k - 2] == '*' {
            // k 是 `*/` 之后的位置，往回找 `/**`。之前找的是 `*/`，
            // 结果会跨到上一个注释，把中间的字段声明一起当成注释内容。
            let end = k;
            let mut start = None;
            let mut j = end.saturating_sub(1);
            while j >= 1 {
                if self.c[j - 1] == '/' && self.c[j] == '*' && j + 1 < end && self.c[j + 1] == '*' {
                    start = Some(j - 1);
                    break;
                }
                j -= 1;
            }
            if let Some(start) = start {
                let raw: String = self.c[start..end].iter().collect();
                return clean_doc(&raw);
            }
        }
        // 兼容常见的 `// 中文注释`：紧贴在注解/方法前面的连续单行注释也当作说明。
        self.line_comments_before(i)
    }

    fn line_comments_before(&self, i: usize) -> String {
        let mut lines: Vec<String> = Vec::new();
        let mut k = i;
        loop {
            while k > 0 && self.c[k - 1].is_whitespace() {
                k -= 1;
            }
            if k == 0 {
                break;
            }
            let mut line_start = k;
            while line_start > 0
                && self.c[line_start - 1] != '\n'
                && self.c[line_start - 1] != '\r'
            {
                line_start -= 1;
            }
            let line: String = self.c[line_start..k].iter().collect();
            let trimmed = line.trim();
            let Some(rest) = trimmed.strip_prefix("//") else {
                break;
            };
            lines.push(rest.trim().to_string());
            k = line_start;
        }
        lines.reverse();
        lines
            .into_iter()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn walk_top(
        &self,
        package: &str,
        file: &str,
        constants: &HashMap<String, String>,
        mappings: &HashMap<String, String>,
        apis: &mut Vec<Api>,
        classes: &mut Vec<ClassInfo>,
    ) {
        let mut i = 0;
        let mut pending: Vec<Ann> = Vec::new();
        let mut doc_anchor: Option<usize> = None;
        while i < self.m.len() {
            i = self.skip_ws(i);
            if i >= self.m.len() {
                break;
            }
            if self.m[i] == '@' {
                match self.annotation_at(i) {
                    Some((name, args, end)) => {
                        pending.push(Ann {
                            name,
                            args,
                            start: i,
                        });
                        i = end;
                    }
                    None => i += 1,
                }
                continue;
            }
            if let Some((w, j)) = self.word_at(i) {
                // Kotlin 的类修饰符会夹在 class 前面，先跳过再按类型声明处理
                if self.kotlin
                    && matches!(
                        w.as_str(),
                        "data" | "sealed" | "value" | "annotation" | "inner" | "open" | "abstract"
                    )
                {
                    doc_anchor.get_or_insert(i);
                    i = j;
                    continue;
                }
                if matches!(
                    w.as_str(),
                    "class" | "interface" | "enum" | "record" | "object"
                ) {
                    let name = self
                        .ident_at(self.skip_ws(j))
                        .map(|(n, _)| n)
                        .unwrap_or_default();
                    let brace = self.find("{", j);
                    let ctor_paren = self.find("(", j);
                    if self.kotlin
                        && (ctor_paren.is_some() && brace.map_or(true, |b| ctor_paren.unwrap() < b))
                    {
                        // Kotlin 的构造参数（data class UserVO(val a: String)）没有方法体时，
                        // 字段直接写在括号里，不能等花括号。
                        let paren = ctor_paren.unwrap();
                        let Some(paren_close) = self.match_close(paren) else {
                            i = paren + 1;
                            pending.clear();
                            doc_anchor = None;
                            continue;
                        };
                        let doc = self.doc_before(
                            doc_anchor.or(pending.first().map(|a| a.start)).unwrap_or(i),
                        );
                        let mut fields = self.kotlin_constructor_fields(paren + 1, paren_close);
                        apply_field_docs(&doc, &mut fields);
                        classes.push(ClassInfo {
                            name: name.clone(),
                            package: package.to_string(),
                            doc: doc.clone(),
                            fields,
                            parent: self.parent_of(j),
                            interfaces: self.interfaces_of(j, w == "interface"),
                            base_path: String::new(),
                            methods: Vec::new(),
                            method_names: HashSet::new(),
                            controller: false,
                            is_interface: w == "interface",
                            ignored: has_ignore_annotation(&pending),
                            from_jar: false,
                        });
                        let body_brace = brace.filter(|&b| {
                            b > paren_close && !self.has_type_keyword_between(paren_close + 1, b)
                        });
                        if let Some(b) = body_brace {
                            if let Some(close) = self.match_close(b) {
                                self.walk_class(
                                    package,
                                    file,
                                    constants,
                                    mappings,
                                    &name,
                                    doc,
                                    &pending,
                                    b,
                                    close,
                                    w == "enum",
                                    apis,
                                    classes,
                                );
                                i = close + 1;
                                pending.clear();
                                doc_anchor = None;
                                continue;
                            }
                        }
                        i = paren_close + 1;
                        pending.clear();
                        doc_anchor = None;
                        continue;
                    }
                    if let Some(brace) = brace {
                        if let Some(close) = self.match_close(brace) {
                            let doc = self.doc_before(
                                doc_anchor.or(pending.first().map(|a| a.start)).unwrap_or(i),
                            );
                            let parent = if w == "interface" {
                                None
                            } else {
                                self.parent_of(j)
                            };
                            let interfaces = self.interfaces_of(j, w == "interface");
                            let info = ClassInfo {
                                name: name.clone(),
                                package: package.to_string(),
                                doc: doc.clone(),
                                fields: Vec::new(),
                                parent,
                                interfaces,
                                base_path: String::new(),
                                methods: Vec::new(),
                                method_names: HashSet::new(),
                                controller: false,
                                is_interface: w == "interface",
                                ignored: has_ignore_annotation(&pending),
                                from_jar: false,
                            };
                            classes.push(info);
                            let is_enum = w == "enum";
                            self.walk_class(
                                package, file, constants, mappings, &name, doc, &pending, brace,
                                close, is_enum, apis, classes,
                            );
                            i = close + 1;
                            pending.clear();
                            doc_anchor = None;
                            continue;
                        }
                    }
                    i = j;
                    pending.clear();
                    doc_anchor = None;
                    continue;
                }
                // 修饰符不改变“后面跟着类型声明”的事实，继续往后看
                if is_modifier(&w) {
                    doc_anchor.get_or_insert(i);
                    i = j;
                    continue;
                }
                // Kotlin 的 package/import 没有分号，不能按 Java 跳到花括号，
                // 否则会把紧跟其后的类声明一起吞掉。
                if self.kotlin && matches!(w.as_str(), "package" | "import") {
                    let end = self.find("\n", j).unwrap_or(self.m.len());
                    i = end + 1;
                    pending.clear();
                    doc_anchor = None;
                    continue;
                }
                // package/import/其他顶层语句
                let semi = self.find(";", j).unwrap_or(usize::MAX);
                let brace = self.find("{", j).unwrap_or(usize::MAX);
                let end = semi.min(brace);
                let end = if end == usize::MAX { self.m.len() } else { end };
                i = end + 1;
                pending.clear();
                doc_anchor = None;
                continue;
            }
            i += 1;
            pending.clear();
            doc_anchor = None;
        }
    }

    /// Kotlin 无类体的 `data class Foo(...)` 后面若紧跟另一个声明，
    /// 不能把那个声明里的 `{` 当成自己的类体。
    fn has_type_keyword_between(&self, start: usize, end: usize) -> bool {
        let mut k = start;
        while k < end {
            if let Some((word, next)) = self.word_at(k) {
                if matches!(
                    word.as_str(),
                    "class" | "interface" | "object" | "enum" | "fun" | "val" | "var"
                ) {
                    return true;
                }
                k = next;
            } else {
                k += 1;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_class(
        &self,
        package: &str,
        file: &str,
        constants: &HashMap<String, String>,
        mappings: &HashMap<String, String>,
        class_name: &str,
        class_doc: String,
        class_anns: &[Ann],
        body_start: usize,
        body_end: usize,
        is_enum: bool,
        apis: &mut Vec<Api>,
        classes: &mut Vec<ClassInfo>,
    ) {
        // JAX-RS 的 @Path 与 OpenFeign 的 @FeignClient 接口同样产出接口清单
        let is_controller = class_anns.iter().any(|a| {
            matches!(
                a.name.as_str(),
                "RestController" | "Controller" | "FeignClient" | "Path"
            )
        }) || class_anns.iter().any(|a| {
            mappings
                .get(&a.name)
                .is_some_and(|name| matches!(name.as_str(), "RestController" | "Controller"))
        });
        // 类级忽略标记（`@ApiIgnore` / `@Hidden`）要作用到整个类的接口
        let class_ignored = has_ignore_annotation(class_anns);
        let class_mapped = mapped_annotations(class_anns, mappings);
        let base_path = class_mapped
            .iter()
            .find(|a| a.name == "RequestMapping" || a.name == "Path")
            .map(|a| {
                mapping_paths(std::slice::from_ref(a), &constants)
                    .0
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            })
            .or_else(|| {
                class_anns
                    .iter()
                    .find(|a| a.name == "FeignClient")
                    .and_then(|a| a.args.as_deref())
                    .and_then(|args| {
                        named_value(args, "path").or_else(|| named_value(args, "value"))
                    })
            })
            .unwrap_or_default();

        let mut i = body_start + 1;
        let mut pending: Vec<Ann> = Vec::new();
        while i < body_end {
            i = self.skip_ws(i);
            if i >= body_end {
                break;
            }
            if self.m[i] == '@' {
                match self.annotation_at(i) {
                    Some((name, args, end)) => {
                        pending.push(Ann {
                            name,
                            args,
                            start: i,
                        });
                        i = end;
                    }
                    None => i += 1,
                }
                continue;
            }
            if let Some((w, j)) = self.word_at(i) {
                // 嵌套类型不当 Controller 用，但它的字段要收进来：
                // 项目里大量请求体写成 Outer.Inner 形式的静态内部类。
                if matches!(
                    w.as_str(),
                    "class" | "interface" | "enum" | "record" | "object"
                ) {
                    let inner = self
                        .ident_at(self.skip_ws(j))
                        .map(|(n, _)| n)
                        .unwrap_or_default();
                    if let (Some(b), false) = (self.find("{", j), inner.is_empty()) {
                        if let Some(close) = self.match_close(b) {
                            let full = format!("{class_name}.{inner}");
                            let doc =
                                self.doc_before(pending.first().map(|a| a.start).unwrap_or(i));
                            classes.push(ClassInfo {
                                name: full.clone(),
                                package: package.to_string(),
                                doc: doc.clone(),
                                fields: Vec::new(),
                                // 内部类也可能继承基类，按真实 extends 记录，别把外层类当父类
                                parent: if w == "interface" {
                                    None
                                } else {
                                    self.parent_of(j)
                                },
                                interfaces: self.interfaces_of(j, w == "interface"),
                                base_path: String::new(),
                                methods: Vec::new(),
                                method_names: HashSet::new(),
                                controller: false,
                                is_interface: w == "interface",
                                ignored: has_ignore_annotation(&pending),
                                from_jar: false,
                            });
                            // 递归进去，多层嵌套和嵌套里的继承都能拿到
                            self.walk_class(
                                package,
                                file,
                                constants,
                                mappings,
                                &full,
                                doc,
                                &pending,
                                b,
                                close,
                                w == "enum",
                                apis,
                                classes,
                            );
                            i = close + 1;
                            pending.clear();
                            continue;
                        }
                    }
                    i = j;
                    pending.clear();
                    continue;
                }
                if is_modifier(&w) {
                    i = j;
                    continue;
                }
            }
            // 找签名里的第一个左括号
            let mut j = i;
            let mut paren = None;
            while j < body_end {
                match self.m[j] {
                    '(' => {
                        paren = Some(j);
                        break;
                    }
                    ';' | '{' | '}' => break,
                    _ => j += 1,
                }
            }
            let Some(p) = paren else {
                // 字段或块：跳到语句结束
                let end = self.find(";", j).unwrap_or(j);
                let brace = self.find("{", j).unwrap_or(usize::MAX);
                i = if brace < end {
                    self.match_close(brace).map(|c| c + 1).unwrap_or(brace + 1)
                } else {
                    end + 1
                };
                pending.clear();
                continue;
            };
            let Some(close) = self.match_close(p) else {
                i = p + 1;
                pending.clear();
                continue;
            };
            let after = self.skip_ws(close + 1);
            let is_method = self.m.get(after) == Some(&'{')
                || self.m.get(after) == Some(&';')
                || self.at(after, "throws")
                || (self.kotlin && matches!(self.m.get(after), Some(':') | Some('=')));
            if !is_method {
                i = close + 1;
                pending.clear();
                continue;
            }

            let name_start = {
                let mut k = p;
                while k > i && (self.m[k - 1].is_whitespace()) {
                    k -= 1;
                }
                let mut e = k;
                while e > i && is_ident_part(self.m[e - 1]) {
                    e -= 1;
                }
                e
            };
            let method_name = self.text(name_start, {
                let mut k = name_start;
                while k < p && is_ident_part(self.m[k]) {
                    k += 1;
                }
                k
            });

            if !method_name.is_empty() {
                if let Some(info) = classes.iter_mut().find(|c| c.name == class_name) {
                    info.method_names.insert(method_name.clone());
                }
                let mapped = mapped_annotations(&pending, mappings);
                if let Some((http, _sub_path)) = mapping_of(&mapped, &constants) {
                    let doc = self.doc_before(pending.first().map(|a| a.start).unwrap_or(i));
                    let (line, column) =
                        self.line_col(pending.first().map(|a| a.start).unwrap_or(i));
                    let return_type = if self.kotlin {
                        self.kotlin_return_type(close + 1, body_end)
                    } else {
                        self.return_type(i, name_start)
                    };
                    let mut params = self.params_text(p + 1, close);
                    apply_param_docs(&doc, &mut params);
                    // Swagger 的 `@ApiOperation` 优先于 Javadoc 首行；
                    // 两者都没有时保持方法名。
                    let mut swagger_summary =
                        annotation_value(&pending, "ApiOperation", &["value", "notes"]);
                    if swagger_summary.is_empty() {
                        swagger_summary = annotation_value(&pending, "Operation", &["summary"]);
                    }
                    let mut swagger_desc = annotation_value(&pending, "ApiOperation", &["notes"]);
                    if swagger_desc.is_empty() {
                        swagger_desc = annotation_value(&pending, "Operation", &["description"]);
                    }
                    let (paths, path_ref) = mapping_paths(&mapped, &constants);
                    // 一个方法声明多个路径时，按官方插件的做法展开成多个接口，
                    // 第一个保留主路径，其余进入 alt_paths 供 UI 展示。
                    let mut expanded: Vec<String> = paths
                        .into_iter()
                        .map(|sub| {
                            let mut full = join_path(&base_path, &sub);
                            if full.is_empty() {
                                full = "/".into();
                            }
                            full
                        })
                        .collect();
                    if expanded.is_empty() {
                        expanded.push(if base_path.is_empty() {
                            "/".into()
                        } else {
                            join_path(&base_path, "")
                        });
                    }
                    let primary = expanded.remove(0);
                    let deprecated = is_deprecated(&pending, &doc);
                    let ignored = class_ignored || has_ignore_annotation(&pending);
                    let api = Api {
                        name: method_name.clone(),
                        method: http,
                        path: primary,
                        alt_paths: expanded,
                        path_ref,
                        base_path: base_path.clone(),
                        summary: if swagger_summary.is_empty() {
                            doc_summary(&doc)
                        } else {
                            swagger_summary
                        },
                        description: if swagger_desc.is_empty() {
                            doc_body(&doc)
                        } else {
                            swagger_desc
                        },
                        params,
                        returns: return_type,
                        returns_doc: doc_tag(&doc, "return"),
                        deprecated,
                        ignored,
                        class_name: class_name.into(),
                        package: package.into(),
                        file: file.into(),
                        line,
                        column,
                                };
                    if let Some(info) = classes.iter_mut().find(|c| c.name == class_name) {
                        info.methods.push(api.clone());
                    }
                    if is_controller {
                        apis.push(api);
                    }
                }
            }

            let mut advance = after + 1;
            if self.kotlin {
                let mut k = close + 1;
                while k < body_end && !matches!(self.m[k], '{' | '=' | ';' | '\n') {
                    k += 1;
                }
                if self.m.get(k) == Some(&'{') {
                    advance = self.match_close(k).map(|c| c + 1).unwrap_or(k + 1);
                } else if self.m.get(k) == Some(&'=') {
                    let mut e = k;
                    while e < body_end && self.m[e] != '\n' {
                        e += 1;
                    }
                    advance = e + 1;
                } else if k < body_end {
                    advance = k + 1;
                }
            } else if self.m.get(after) == Some(&'{') {
                advance = self.match_close(after).map(|c| c + 1).unwrap_or(after + 1);
            } else {
                advance = after + 1;
            }
            i = advance;
            pending.clear();
        }

        // 记录字段，供生成请求/响应示例用
        if !is_enum {
            if let Some(info) = classes
                .iter_mut()
                .find(|c| c.name == class_name && c.doc == class_doc)
            {
                let mut fields = info.fields.clone();
                let body_fields = if self.kotlin {
                    self.kotlin_class_fields(body_start, body_end)
                } else {
                    self.class_fields(body_start, body_end)
                };
                for field in body_fields {
                    if !fields.iter().any(|f| f.name == field.name) {
                        fields.push(field);
                    }
                }
                info.fields = fields;
                info.base_path = base_path;
                info.controller = is_controller;
            }
        }
    }

    /// Kotlin 构造参数里的 val / var 就是 DTO 字段，注解和默认值都要剥离。
    fn kotlin_constructor_fields(&self, start: usize, end: usize) -> Vec<Field> {
        let mut out = Vec::new();
        for part in split_top(&self.text(start, end), ',') {
            let mut decl = part.trim();
            if decl.is_empty() {
                continue;
            }
            // 注解要参与必填/废弃/说明判断，不能直接丢掉
            let mut required = false;
            let mut deprecated = false;
            let mut description = String::new();
            decl =
                consume_kotlin_annotations(decl, &mut required, &mut deprecated, &mut description);
            for prefix in ["val ", "var "] {
                if let Some(rest) = decl.strip_prefix(prefix) {
                    decl = rest.trim_start();
                    break;
                }
            }
            let decl = decl.split('=').next().unwrap_or(decl).trim();
            let Some((name, ty)) = decl.split_once(':') else {
                continue;
            };
            let name = name.trim();
            let ty = ty.trim().trim_end_matches(',');
            if name.is_empty() || ty.is_empty() || name.contains('(') {
                continue;
            }
            out.push(Field {
                name: name.to_string(),
                ty: ty.to_string(),
                doc: description,
                required,
                deprecated,
            });
        }
        out
    }

    /// Kotlin 类体里的属性声明（val/var name: Type），忽略函数和初始化块。
    fn kotlin_class_fields(&self, body_start: usize, body_end: usize) -> Vec<Field> {
        let mut out = Vec::new();
        let mut i = body_start + 1;
        let mut pending_required = false;
        let mut pending_deprecated = false;
        let mut pending_description = String::new();
        let mut pending_doc = String::new();
        while i < body_end {
            i = self.skip_ws(i);
            if i >= body_end {
                break;
            }
            if self.m[i] == '@' {
                if pending_doc.is_empty() {
                    pending_doc = self.doc_before(i);
                }
                if let Some((name, args, end)) = self.kotlin_annotation_at(i) {
                    annotation_meta(
                        &name,
                        args.as_deref(),
                        &mut pending_required,
                        &mut pending_deprecated,
                        &mut pending_description,
                    );
                    i = end;
                } else {
                    i += 1;
                }
                continue;
            }
            let doc = if pending_doc.is_empty() {
                self.doc_before(i)
            } else {
                std::mem::take(&mut pending_doc)
            };
            let mut j = i;
            let mut depth = 0i32;
            let mut end = body_end;
            while j < body_end {
                match self.m[j] {
                    '(' | '[' | '<' => depth += 1,
                    ')' | ']' | '>' => depth -= 1,
                    '\n' if depth <= 0 => {
                        end = j;
                        break;
                    }
                    ';' | '}' if depth <= 0 => {
                        end = j;
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            let line = self.text(i, end).trim().to_string();
            let is_property = line.starts_with("val ")
                || line.starts_with("var ")
                || line.starts_with("override val ")
                || line.starts_with("override var ");
            if is_property {
                let mut decl = line.as_str();
                if let Some(rest) = decl.strip_prefix("override ") {
                    decl = rest;
                }
                for prefix in ["val ", "var "] {
                    if let Some(rest) = decl.strip_prefix(prefix) {
                        decl = rest.trim_start();
                        break;
                    }
                }
                let decl = decl.split('=').next().unwrap_or(decl);
                if let Some((name, ty)) = decl.split_once(':') {
                    let name = name.trim();
                    let ty = ty.trim();
                    if !name.is_empty() && !ty.is_empty() {
                        let field_doc = if pending_description.is_empty() {
                            doc.clone()
                        } else {
                            std::mem::take(&mut pending_description)
                        };
                        out.push(Field {
                            name: name.to_string(),
                            ty: ty.to_string(),
                            doc: field_doc,
                            required: pending_required
                                || doc.contains("@NotNull")
                                || doc.contains("@NotBlank"),
                            deprecated: pending_deprecated || doc.contains("@Deprecated"),
                        });
                    }
                }
            } else if line.starts_with("fun ") {
                // 方法体内部的换行不当作字段，直接跳到配对的右花括号
                let rest_after = self.text(i, body_end);
                if let Some(brace) = rest_after.find('{') {
                    let abs = i + rest_after[..brace].chars().count();
                    if let Some(close) = self.match_close(abs) {
                        i = close + 1;
                        continue;
                    }
                }
            }
            pending_required = false;
            pending_deprecated = false;
            pending_description.clear();
            i = end + 1;
        }
        out
    }

    /// Kotlin 注解带上 `field:` / `get:` 等使用位置限定符，解析时一并吃掉。
    fn kotlin_annotation_at(&self, i: usize) -> Option<(String, Option<String>, usize)> {
        if self.m.get(i) != Some(&'@') {
            return None;
        }
        let start = i + 1;
        let mut j = start;
        while j < self.m.len() && (is_ident_part(self.m[j]) || self.m[j] == '.' || self.m[j] == ':')
        {
            j += 1;
        }
        if j == start {
            return None;
        }
        let raw = self.text(start, j);
        let name = raw
            .rsplit(|c| c == '.' || c == ':')
            .next()
            .unwrap_or(&raw)
            .to_string();
        let k = self.skip_ws(j);
        if self.m.get(k) == Some(&'(') {
            let close = self.match_close(k)?;
            return Some((name, Some(self.text(k + 1, close)), close + 1));
        }
        Some((name, None, j))
    }

    /// Kotlin 函数返回类型写在 `)` 后面的 `: Type`，遇到函数体或表达式体为止。
    fn kotlin_return_type(&self, from: usize, body_end: usize) -> String {
        let mut k = self.skip_ws(from);
        if k >= body_end || self.m[k] != ':' {
            return String::new();
        }
        k = self.skip_ws(k + 1);
        let start = k;
        let mut depth = 0i32;
        while k < body_end {
            match self.m[k] {
                '<' | '(' => depth += 1,
                '>' | ')' => depth = depth.saturating_sub(1),
                '{' | '=' if depth <= 0 => break,
                '\n' if depth <= 0 => break,
                _ => {}
            }
            k += 1;
        }
        self.text(start, k).trim().to_string()
    }

    fn class_fields(&self, body_start: usize, body_end: usize) -> Vec<Field> {
        let mut out = Vec::new();
        let mut i = body_start + 1;
        while i < body_end {
            i = self.skip_ws(i);
            if i >= body_end {
                break;
            }
            // 字段前的注解要先保留在声明文本里，parse_field 才能读到
            // @NotNull / @Schema / @Deprecated；但找语句结束符时跳过注解参数，
            // 避免注解里的花括号被误当成代码块。
            let start = i;
            let mut scan = i;
            loop {
                scan = self.skip_ws(scan);
                if scan < body_end && self.m[scan] == '@' {
                    match self.annotation_at(scan) {
                        Some((_, _, end)) => scan = end,
                        None => break,
                    }
                } else {
                    break;
                }
            }
            if scan >= body_end {
                break;
            }
            let mut j = scan;
            let mut stop = None;
            while j < body_end {
                match self.m[j] {
                    ';' | '{' | '}' => {
                        stop = Some(j);
                        break;
                    }
                    _ => j += 1,
                }
            }
            let Some(stop) = stop else { break };
            if self.m[stop] == ';' {
                let decl = self.text(start, stop);
                if let Some(f) = parse_field(&decl, &self.doc_before(start)) {
                    out.push(f);
                }
                i = stop + 1;
            } else {
                i = self.match_close(stop).map(|c| c + 1).unwrap_or(stop + 1);
            }
        }
        out
    }

    fn return_type(&self, start: usize, name_start: usize) -> String {
        let raw = self.text(start, name_start);
        let mut t = raw.trim();
        loop {
            let before = t;
            for m in [
                "public",
                "private",
                "protected",
                "static",
                "final",
                "abstract",
                "synchronized",
                "native",
                "default",
            ] {
                if let Some(rest) = t.strip_prefix(m) {
                    if rest.starts_with(char::is_whitespace) {
                        t = rest.trim_start();
                    }
                }
            }
            if t == before {
                break;
            }
        }
        t.trim().to_string()
    }

    fn params_text(&self, start: usize, end: usize) -> Vec<Param> {
        let text = self.text(start, end);
        let mut out = Vec::new();
        for (order, raw) in split_top(&text, ',').into_iter().enumerate() {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            if let Some(mut p) = parse_param(raw) {
                p.order = order;
                out.push(p);
            }
        }
        out
    }
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_' || ch == '$'
}

fn is_ident_part(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

/// 顶层 `public final class` 这类修饰符要先跳过，否则会被当成语句直接跳到分号，
/// 把整个类体漏掉。
fn is_modifier(word: &str) -> bool {
    matches!(
        word,
        "public"
            | "private"
            | "protected"
            | "static"
            | "final"
            | "abstract"
            | "sealed"
            | "non-sealed"
            | "strictfp"
            | "data"
            | "value"
            | "annotation"
            | "inner"
            | "open"
            | "suspend"
            | "override"
            | "operator"
            | "inline"
            | "tailrec"
            | "infix"
            | "external"
    )
}

/// 按顶层分隔符切分，忽略尖括号、圆括号和方括号里的内容。
fn split_top(text: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escape = false;
    for ch in text.chars() {
        if in_str {
            buf.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_str = true;
                buf.push(ch);
            }
            '(' | '[' | '<' | '{' => {
                depth += 1;
                buf.push(ch);
            }
            ')' | ']' | '>' | '}' => {
                depth -= 1;
                buf.push(ch);
            }
            c if c == sep && depth == 0 => {
                out.push(std::mem::take(&mut buf));
            }
            c => buf.push(c),
        }
    }
    if !buf.trim().is_empty() {
        out.push(buf);
    }
    out
}

fn mapping_of(anns: &[Ann], constants: &HashMap<String, String>) -> Option<(String, String)> {
    let jaxrs = anns.iter().find_map(|a| match a.name.as_str() {
        "GET" => Some("GET"),
        "POST" => Some("POST"),
        "PUT" => Some("PUT"),
        "DELETE" => Some("DELETE"),
        "PATCH" => Some("PATCH"),
        "HEAD" => Some("HEAD"),
        "OPTIONS" => Some("OPTIONS"),
        _ => None,
    });
    for a in anns {
        let m = match a.name.as_str() {
            "GetMapping" => "GET",
            "PostMapping" => "POST",
            "PutMapping" => "PUT",
            "DeleteMapping" => "DELETE",
            "PatchMapping" => "PATCH",
            "RequestMapping" => request_method(a),
            _ => continue,
        };
        return Some((m.into(), mapping_path(a)));
    }
    // JAX-RS 由 HTTP 方法注解加 @Path 共同声明，和 Spring 的 @GetMapping 对应
    if let Some(method) = jaxrs {
        let path = mapping_paths(anns, constants)
            .0
            .into_iter()
            .find(|p| !p.is_empty())
            .unwrap_or_default();
        return Some((method.into(), path));
    }
    None
}

/// 方法上声明的全部路径。`@GetMapping({"a", "b"})` 与
/// `@RequestMapping(path = {"/a", "/b"})` 都要展开，否则会漏掉接口。
/// 路径写成常量引用（`ApiPaths.USER`）时，用常量表还原；
/// 常量表里还没有时把引用名带出去，等扫描完再回填。
fn mapping_paths(
    anns: &[Ann],
    constants: &HashMap<String, String>,
) -> (Vec<String>, Option<String>) {
    for a in anns {
        let matched = is_mapping_annotation(&a.name);
        if !matched {
            continue;
        }
        let Some(args) = &a.args else {
            return (vec![String::new()], None);
        };
        // 显式 value/path 优先；位置参数（如 @PostMapping("/queryForPage")）也不能漏。
        let mut explicit: Option<String> = None;
        let mut positional: Vec<String> = Vec::new();
        for part in split_top(args, ',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            match named_arg(part) {
                Some(("value", value)) => {
                    explicit = Some(value.to_string());
                    break;
                }
                Some(("path", value)) => {
                    if explicit.is_none() {
                        explicit = Some(value.to_string());
                    }
                }
                Some(_) => {}
                None => positional.push(part.to_string()),
            }
        }
        for target in explicit.iter().chain(positional.iter()) {
            let (paths, pending) = mapping_expr_paths(target, constants);
            if !paths.is_empty() || pending.is_some() {
                return (paths, pending);
            }
        }
        return (vec![String::new()], None);
    }
    (Vec::new(), None)
}

/// 注解参数形如 `name = value` 时拆出属性名；位置参数字符串里带 `=` 不算属性赋值。
fn named_arg(part: &str) -> Option<(&str, &str)> {
    let (key, value) = part.split_once('=')?;
    let key = key.trim();
    if !key.is_empty() && key.chars().all(is_ident_part) {
        Some((key, value))
    } else {
        None
    }
}

/// 解析单个注解路径表达式：支持字符串、字符串数组和常量引用。
fn mapping_expr_paths(
    target: &str,
    constants: &HashMap<String, String>,
) -> (Vec<String>, Option<String>) {
    let trimmed = target.trim();
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
        .or_else(|| {
            trimmed
                .strip_prefix('[')
                .and_then(|value| value.strip_suffix(']'))
        })
        .unwrap_or(trimmed);
    let mut paths = Vec::new();
    let mut pending = None;
    for item in split_top(inner, ',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let literals = string_literals(item);
        if !literals.is_empty() {
            paths.extend(literals);
            continue;
        }
        let refs = identifier_refs(item);
        let resolved: Vec<String> = refs
            .iter()
            .filter_map(|r| constants.get(r).cloned())
            .collect();
        if !resolved.is_empty() {
            paths.extend(resolved);
        } else if pending.is_none() {
            pending = refs.first().cloned();
        }
    }
    if paths.is_empty() {
        (vec![String::new()], pending)
    } else {
        (paths, None)
    }
}

/// Spring 映射注解与 Swagger 的映射注解都算路径声明。
fn is_mapping_annotation(name: &str) -> bool {
    matches!(
        name,
        "GetMapping"
            | "PostMapping"
            | "PutMapping"
            | "DeleteMapping"
            | "PatchMapping"
            | "RequestMapping"
            | "Path"
    )
}

/// 取出注解参数里的标识符引用，用于查常量表。
fn identifier_refs(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in args.chars() {
        if is_ident_part(ch) || ch == '.' {
            cur.push(ch);
            continue;
        }
        if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 取注解里 `key = "..."` 或 `key = {"...", "..."}` 的字符串列表。
/// 只认顶层赋值，避免把 `defaultValue = "x"` 里的字符串当成路径。
fn annotation_strings(args: &str, key: &str) -> Option<Vec<String>> {
    for part in split_top(args, ',') {
        let part = part.trim();
        let Some((name, value)) = named_arg(part) else {
            continue;
        };
        if name != key {
            continue;
        }
        let values = string_literals(value);
        if !values.is_empty() {
            return Some(values);
        }
    }
    None
}

/// 取注解里某个属性的第一个字符串，兼容 `path = "/x"` 与 `value = "/x"`。
fn named_value(args: &str, key: &str) -> Option<String> {
    annotation_strings(args, key).and_then(|items| items.into_iter().next())
}

/// `@ApiIgnore` / `@Hidden` / `@JsonIgnore` 表示不对外暴露。
fn has_ignore_annotation(anns: &[Ann]) -> bool {
    anns.iter()
        .any(|a| matches!(a.name.as_str(), "ApiIgnore" | "Hidden" | "JsonIgnore"))
}

/// 方法或 Javadoc 声明了废弃。
fn is_deprecated(anns: &[Ann], doc: &str) -> bool {
    anns.iter().any(|a| a.name == "Deprecated")
        || doc
            .lines()
            .any(|l| l.trim_start().starts_with("@deprecated"))
}

/// Javadoc 正文：去掉标签行，保留多行说明。
fn doc_body(doc: &str) -> String {
    doc.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('@'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 取 Javadoc 单个标签的说明，例如 `@return`、`@author`。
fn doc_tag(doc: &str, tag: &str) -> String {
    let prefix = format!("@{tag}");
    doc.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix(&prefix))
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// 取某个注解的字符串参数；`keys` 按优先级尝试。
fn annotation_value(anns: &[Ann], annotation: &str, keys: &[&str]) -> String {
    let Some(a) = anns.iter().find(|a| a.name == annotation) else {
        return String::new();
    };
    let Some(args) = &a.args else {
        return String::new();
    };
    for key in keys {
        if let Some(v) = annotation_strings(args, key).and_then(|l| l.into_iter().next()) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    // 位置参数：`@ApiOperation("说明")`
    string_literals(args).into_iter().next().unwrap_or_default()
}

/// 把 `@param name 说明` 填回参数描述，比只显示类型更接近官方插件的文档效果。
fn apply_param_docs(doc: &str, params: &mut [Param]) {
    for line in doc.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("@param") else {
            continue;
        };
        let mut parts = rest.trim().splitn(2, char::is_whitespace);
        let Some(name) = parts.next().filter(|n| !n.is_empty()) else {
            continue;
        };
        let text = parts.next().unwrap_or("").trim();
        if text.is_empty() {
            continue;
        }
        if let Some(p) = params.iter_mut().find(|p| p.name == name) {
            p.description = text.to_string();
        }
    }
}

/// 注解对 DTO 字段的通用影响：必填、废弃与说明。
fn annotation_meta(
    name: &str,
    args: Option<&str>,
    required: &mut bool,
    deprecated: &mut bool,
    description: &mut String,
) {
    let simple = name.rsplit(|c| c == '.' || c == ':').next().unwrap_or(name);
    if matches!(
        simple,
        "NotNull" | "NotBlank" | "NotEmpty" | "NonNull" | "Required"
    ) {
        *required = true;
    }
    if simple == "Deprecated" {
        *deprecated = true;
    }
    let Some(args) = args else { return };
    if args.contains("required = true")
        || args.contains("required=true")
        || args.contains("REQUIRED")
        || args.contains("nullable = false")
        || args.contains("nullable=false")
    {
        *required = true;
    }
    if description.is_empty() && matches!(simple, "Schema" | "ApiModelProperty" | "ApiParam") {
        let text = annotation_doc(args);
        if !text.is_empty() {
            *description = text;
        }
    }
}

/// 吃掉 Kotlin 声明前的注解链（支持 `@field:NotNull` 这样的使用位置限定）。
fn consume_kotlin_annotations<'a>(
    mut decl: &'a str,
    required: &mut bool,
    deprecated: &mut bool,
    description: &mut String,
) -> &'a str {
    loop {
        decl = decl.trim_start();
        if !decl.starts_with('@') {
            break;
        }
        let after = &decl[1..];
        let name_end = after
            .find(|c: char| !(is_ident_part(c) || c == '.' || c == ':'))
            .unwrap_or(after.len());
        if name_end == 0 {
            break;
        }
        let name = &after[..name_end];
        let after_name = &after[name_end..];
        let trimmed = after_name.trim_start();
        let (args, rest) = if trimmed.starts_with('(') {
            let mut depth = 0i32;
            let mut cut = trimmed.len();
            for (idx, ch) in trimmed.char_indices() {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth -= 1;
                    if depth == 0 {
                        cut = idx + 1;
                        break;
                    }
                }
            }
            (Some(&trimmed[1..cut.saturating_sub(1)]), &trimmed[cut..])
        } else {
            (None, after_name)
        };
        annotation_meta(name, args, required, deprecated, description);
        decl = rest;
    }
    decl
}

/// 把类 KDoc 的 `@param 参数名 说明` 补到构造参数字段上。
fn apply_field_docs(doc: &str, fields: &mut [Field]) {
    for line in doc.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("@param") else {
            continue;
        };
        let mut parts = rest.trim().splitn(2, char::is_whitespace);
        let Some(name) = parts.next().filter(|n| !n.is_empty()) else {
            continue;
        };
        let text = parts.next().unwrap_or("").trim();
        if text.is_empty() {
            continue;
        }
        if let Some(field) = fields.iter_mut().find(|field| field.name == name) {
            if field.doc.is_empty() {
                field.doc = text.to_string();
            }
        }
    }
}

fn request_method(a: &Ann) -> &'static str {
    let Some(args) = &a.args else { return "GET" };
    for m in ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"] {
        if args.contains(&format!("RequestMethod.{m}")) {
            return m;
        }
    }
    "GET"
}

/// 取 `value = "..."` / `path = "..."`，没有就用第一个字符串字面量。
fn mapping_path(a: &Ann) -> String {
    mapping_paths(std::slice::from_ref(a), &HashMap::new())
        .0
        .into_iter()
        .next()
        .unwrap_or_default()
}

fn string_literals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut escape = false;
    for ch in text.chars() {
        match &mut cur {
            Some(buf) => {
                if escape {
                    buf.push(ch);
                    escape = false;
                } else if ch == '\\' {
                    escape = true;
                } else if ch == '"' {
                    out.push(std::mem::take(buf));
                    cur = None;
                } else {
                    buf.push(ch);
                }
            }
            None => {
                if ch == '"' {
                    cur = Some(String::new());
                }
            }
        }
    }
    out
}

fn join_path(base: &str, sub: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for p in [base, sub] {
        for seg in p.split('/') {
            if !seg.is_empty() {
                parts.push(seg.to_string());
            }
        }
    }
    format!("/{}", parts.join("/"))
}

fn clean_doc(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        let mut l = line.trim();
        if let Some(rest) = l.strip_prefix("/**") {
            l = rest.trim();
        }
        if let Some(rest) = l.strip_suffix("*/") {
            l = rest.trim();
        }
        l = l.trim_start_matches('*').trim();
        if !l.is_empty() {
            lines.push(l.to_string());
        }
    }
    lines.join("\n")
}

fn doc_summary(doc: &str) -> String {
    doc.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('@'))
        .unwrap_or("")
        .to_string()
}

fn parse_param(raw: &str) -> Option<Param> {
    let mut rest = raw.trim();
    let mut kind = ParamKind::Query;
    let mut required = true;
    let mut description = String::new();
    let mut explicit_name: Option<String> = None;

    // 逐个吃掉参数前的注解
    loop {
        rest = rest.trim_start();
        let Some(after_at) = rest.strip_prefix('@') else {
            break;
        };
        let name_len = after_at
            .find(|c: char| !is_ident_part(c) && c != '.')
            .unwrap_or(after_at.len());
        let ann_name = after_at[..name_len]
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_string();
        rest = &after_at[name_len..];
        let mut args = None;
        if rest.trim_start().starts_with('(') {
            let s = rest.trim_start();
            let mut depth = 0i32;
            let mut end = s.len();
            for (i, ch) in s.char_indices() {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
            }
            args = Some(s[1..end.saturating_sub(1)].to_string());
            rest = &s[end..];
        }
        match ann_name.as_str() {
            "PathVariable" | "PathParam" => kind = ParamKind::Path,
            "RequestParam" | "QueryParam" | "MatrixParam" => kind = ParamKind::Query,
            "RequestBody" => {
                kind = ParamKind::Body;
                required = !args
                    .as_deref()
                    .is_some_and(|a| a.contains("required = false"));
            }
            "RequestHeader" | "HeaderParam" => kind = ParamKind::Header,
            "CookieValue" | "CookieParam" => kind = ParamKind::Cookie,
            "RequestPart" => kind = ParamKind::Part,
            "ModelAttribute" | "FormParam" | "BeanParam" => kind = ParamKind::Form,
            _ => {}
        }
        if let Some(a) = &args {
            if a.contains("required = false") || a.contains("required=false") {
                required = false;
            }
            // Swagger 的 `@ApiParam(value = "说明")` 是官方插件会带上的描述。
            if description.is_empty() {
                description = annotation_doc(a);
            }
            explicit_name = annotation_name(a).or(explicit_name);
        }
    }

    // 去掉 final 和类型注解
    rest = rest.trim_start();
    if let Some(r) = rest.strip_prefix("final") {
        rest = r.trim_start();
    }
    // Kotlin 参数写成 `name: Type = default`，vararg 也不是请求参数
    if let Some(r) = rest.strip_prefix("vararg") {
        rest = r.trim_start();
    }
    for prefix in ["val ", "var "] {
        if let Some(r) = rest.strip_prefix(prefix) {
            rest = r.trim_start();
            break;
        }
    }
    let text = rest.trim();
    if text.is_empty() {
        return None;
    }
    if let Some((name_part, ty_part)) = text.split_once(':') {
        let name = explicit_name.unwrap_or_else(|| name_part.trim().to_string());
        let ty = ty_part
            .split('=')
            .next()
            .unwrap_or(ty_part)
            .trim()
            .to_string();
        if name.is_empty() || ty.is_empty() || ty.contains(' ') && ty.contains("->") {
            return None;
        }
        if is_framework_type(&ty) {
            return None;
        }
        let description = if kind == ParamKind::Body {
            ty.clone()
        } else {
            description
        };
        return Some(Param {
            name,
            ty,
            kind,
            required,
            description,
            order: 0,
        });
    }
    // 最后一个标识符是参数名
    let chars: Vec<char> = text.chars().collect();
    let mut end = chars.len();
    while end > 0 && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_ident_part(chars[start - 1]) {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let inferred: String = chars[start..end].iter().collect();
    let ty: String = chars[..start].iter().collect();
    let name = explicit_name.unwrap_or(inferred);
    // 框架注入的参数不是请求数据，生成出来只会是噪音
    if is_framework_type(ty.trim()) {
        return None;
    }
    if kind == ParamKind::Body {
        description = ty.trim().to_string();
    }
    Some(Param {
        name,
        ty: ty.trim().to_string(),
        kind,
        required,
        description,
        order: 0,
    })
}

fn is_framework_type(ty: &str) -> bool {
    const SKIP: [&str; 30] = [
        "HttpServletRequest",
        "HttpServletResponse",
        "HttpSession",
        "Model",
        "ModelMap",
        "ModelAndView",
        "BindingResult",
        "Errors",
        "Principal",
        "Authentication",
        "Locale",
        "TimeZone",
        "InputStream",
        "OutputStream",
        "Reader",
        "Writer",
        "UriComponentsBuilder",
        "RedirectAttributes",
        "SessionStatus",
        "WebRequest",
        "NativeWebRequest",
        "ServerHttpRequest",
        "ServerHttpResponse",
        "HttpHeaders",
        "UriInfo",
        "SecurityContext",
        "AsyncResponse",
        "Request",
        "Response",
        "StreamingOutput",
    ];
    let base = ty.trim_end_matches('>').rsplit('<').next().unwrap_or(ty);
    SKIP.contains(&base)
}

/// 取注解里的显式名字。只有位置参数（`@RequestParam("id")`）或
/// `value=` / `name=` 才算名字；`defaultValue = "false"` 这类不能当参数名，
/// 否则会把 boolean 参数命名成 "false"。
fn annotation_name(args: &str) -> Option<String> {
    let named = |key: &str| -> Option<String> {
        let mut from = 0;
        while let Some(pos) = args[from..].find(key) {
            let at = from + pos;
            let before_ok = at == 0 || !is_ident_part(args[..at].chars().next_back()?);
            let after = &args[at + key.len()..];
            let after_ok = after.trim_start().starts_with('=');
            if before_ok && after_ok {
                let eq = after.find('=')?;
                return string_literals(&after[eq + 1..]).into_iter().next();
            }
            from = at + key.len();
        }
        None
    };
    named("value").or_else(|| named("name")).or_else(|| {
        // 位置参数：第一个 `=` 之前如果有字符串，就是名字
        let head = args.split('=').next().unwrap_or("");
        string_literals(head).into_iter().next()
    })
}

/// 取 `@RequestParam(description = "…")` / `@ApiParam(value = "…")` 的说明文字。
/// 只在显式 key 后取值，避免把 `defaultValue` 当成描述。
fn annotation_doc(args: &str) -> String {
    for key in ["description", "value", "name"] {
        let mut from = 0;
        while let Some(pos) = args[from..].find(key) {
            let at = from + pos;
            if let Some(prev) = args[..at].chars().next_back() {
                if is_ident_part(prev) {
                    from = at + key.len();
                    continue;
                }
            }
            let after = &args[at + key.len()..];
            let after_trim = after.trim_start();
            if !after_trim.starts_with('=') {
                from = at + key.len();
                continue;
            }
            let tail = &after_trim[1..];
            if let Some(s) = string_literals(tail).into_iter().next() {
                return s;
            }
            from = at + key.len();
        }
    }
    String::new()
}

fn parse_field(decl: &str, doc: &str) -> Option<Field> {
    let mut t = decl.trim();
    let mut required = false;
    let mut deprecated = false;
    let mut description = String::new();
    // 跳过注解
    loop {
        t = t.trim_start();
        if !t.starts_with('@') {
            break;
        }
        let after = &t[1..];
        let n = after
            .find(|c: char| !is_ident_part(c) && c != '.')
            .unwrap_or(after.len());
        let ann = after[..n].rsplit('.').next().unwrap_or("");
        t = &after[n..];
        t = t.trim_start();
        if t.starts_with('(') {
            let mut depth = 0i32;
            let mut end = t.len();
            for (i, ch) in t.char_indices() {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
            }
            let args = &t[1..end.saturating_sub(1)];
            if args.contains("required = true")
                || args.contains("required=true")
                || args.contains("REQUIRED")
            {
                required = true;
            }
            // `@Schema(description = "…")` / `@ApiModelProperty(value = "…")`
            if description.is_empty() {
                description = annotation_doc(args);
            }
            t = &t[end..];
        }
        if matches!(ann, "NotNull" | "NotBlank" | "NotEmpty") {
            required = true;
        }
        if ann == "Deprecated" {
            deprecated = true;
        }
    }
    let parts = t.split_whitespace();
    // Lombok 构造注入的依赖几乎都写成 `private final XxxService`，
    // 当成 DTO 字段会把接口示例撑成一堆无关的 service。
    if parts.clone().any(|p| p == "final") {
        return None;
    }
    // 字段声明可能是 `List<String> tags`、`String[] tags` 或 `String tags = "x"`。
    // 从末尾回推变量名，再取它前面的整段作为类型，能保留泛型和数组后缀。
    let mut decl = t.split('=').next().unwrap_or(t).trim();
    // 字段的类型不含访问/修饰关键字，否则模型预览会出现 `private Foo`
    for prefix in [
        "private ",
        "protected ",
        "public ",
        "static ",
        "volatile ",
        "transient ",
    ] {
        while let Some(rest) = decl.strip_prefix(prefix) {
            decl = rest.trim_start();
        }
    }
    let end = decl.trim_end().len();
    let head = decl[..end].trim_end();
    let name_start = head
        .char_indices()
        .rev()
        .find(|(_, c)| !is_ident_part(*c))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let name = head[name_start..].trim().to_string();
    let ty = head[..name_start].trim().to_string();
    if ty.is_empty() || name.is_empty() || name.contains('(') {
        return None;
    }
    let doc = if description.is_empty() {
        doc_summary(doc)
    } else {
        description
    };
    Some(Field {
        name,
        ty,
        doc,
        required,
        deprecated,
    })
}

/// 扫描整个项目（Java 源文件），返回接口和 DTO 字段表。
/// 只按注解找 Controller，不再遍历全部 Java 文件：几千个文件逐个读会超出
/// 单次调用预算，而 Controller 通常只占十分之一。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScanOutcome {
    pub apis: Vec<Api>,
    pub classes: HashMap<String, ClassInfo>,
    /// 命中的 Controller 文件数，用于在界面上说明扫描范围。
    pub files: usize,
    /// 文本检索触顶，说明项目大到可能有遗漏。
    pub limit_hit: bool,
    /// 从依赖 Jar 补进来的 DTO 数量。
    pub jar_classes: usize,
    /// 本次结果直接取自持久缓存，没有重新扫描。
    #[serde(skip)]
    pub cached: bool,
}

/// 类级注解；`\b` 保证不会误伤 `@ControllerAdvice`。
fn controller_query() -> TextQuery {
    let mut names = vec![
        "RestController".to_string(),
        "Controller".to_string(),
        "Path".to_string(),
        "FeignClient".to_string(),
    ];
    names.extend(
        custom_mappings()
            .into_iter()
            .filter_map(|(source, target)| {
                matches!(target.as_str(), "RestController" | "Controller").then_some(source)
            }),
    );
    TextQuery {
        pattern: format!(r"@(?:{})\b", names.join("|")),
        regex: true,
        case_sensitive: true,
        include: vec!["*.java".into(), "*.kt".into()],
        ..Default::default()
    }
}

/// 按类名批量找 DTO 声明；正则长度有上限，所以一次只查一批。
/// 只匹配简单类名：`FirewallForms.Query` 的声明行写的是 `class Query`。
fn class_query(names: &[String]) -> TextQuery {
    TextQuery {
        pattern: format!(r"\b(?:class|interface|record)\s+({})\b", names.join("|")),
        regex: true,
        case_sensitive: true,
        include: vec!["*.java".into(), "*.kt".into()],
        ..Default::default()
    }
}

/// 去掉外层限定名，只留最后一段，用于反查声明。
fn simple_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// 请求体真正要展开的类型名：`Result<UserVO>` 取 `UserVO`，`UserVO` 原样返回。
fn body_type_name(api: &Api) -> Option<String> {
    let body = api.params.iter().find(|p| p.kind == ParamKind::Body)?;
    let ty = body.ty.trim();
    let name = ty
        .split('<')
        .nth(1)
        .and_then(|s| s.split('>').next())
        .unwrap_or(ty);
    let name = name
        .trim()
        .trim_end_matches('?')
        .trim_end_matches("[]")
        .trim_start_matches("out ")
        .trim_start_matches("in ");
    let name = name.to_string();
    if name.is_empty() || name.contains(' ') {
        None
    } else {
        Some(name)
    }
}

/// 扫描给定文件。单独拆出来，便于增量更新复用同一套解析逻辑。
#[allow(dead_code)]
pub fn scan_files(
    project: &Project,
    files: &[String],
    task: Option<&Task>,
) -> (Vec<Api>, HashMap<String, ClassInfo>) {
    scan_files_with(project, files, task, &HashMap::new())
}

/// 带常量表的批量扫描；常量类不在 Controller 文件里时也能展开路径。
pub fn scan_files_with(
    project: &Project,
    files: &[String],
    task: Option<&Task>,
    constants: &HashMap<String, String>,
) -> (Vec<Api>, HashMap<String, ClassInfo>) {
    let mut memo = SourceMemo::new();
    scan_files_with_memo(project, files, task, constants, &mut memo)
}

fn scan_files_with_memo(
    project: &Project,
    files: &[String],
    task: Option<&Task>,
    constants: &HashMap<String, String>,
    memo: &mut SourceMemo,
) -> (Vec<Api>, HashMap<String, ClassInfo>) {
    let mut apis = Vec::new();
    let mut classes = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        if let Some(t) = task {
            if t.is_cancelled() {
                break;
            }
            // 报告进度会续期调用预算，长项目也能扫完
            t.report(i as u32, Some(files.len() as u32), Some(f));
        }
        // 单个文件读失败（编码、权限）不影响整体扫描
        let Some(text) = memo.read(project, f) else {
            continue;
        };
        let (a, c) = scan_text_with(f, &text, constants);
        apis.extend(a);
        for info in c {
            classes.insert(info.name.clone(), info);
        }
    }
    (apis, classes)
}

/// 补全请求体 DTO 与分页基类：按类名反查声明位置，最多追三轮继承。
fn resolve_classes(
    project: &Project,
    apis: &[Api],
    classes: &mut HashMap<String, ClassInfo>,
    limit_hit: &mut bool,
    memo: &mut SourceMemo,
) -> Result<(), Error> {
    for _ in 0..3 {
        let mut wanted: Vec<String> = Vec::new();
        let mut push = |name: &str| {
            let simple = simple_name(name);
            if find_class(classes, name).is_some() || wanted.iter().any(|w| w == simple) {
                return;
            }
            wanted.push(simple.to_string());
        };
        for api in apis {
            if let Some(ty) = body_type_name(api) {
                push(&ty);
            }
        }
        for info in classes.values() {
            if let Some(parent) = &info.parent {
                push(parent);
            }
            for interface in &info.interfaces {
                push(interface);
            }
        }
        if wanted.is_empty() {
            break;
        }
        // 400 个类名拼进正则约 4KB，远低于 16KB 的查询上限
        wanted.truncate(400);
        let found = project.search_text(&class_query(&wanted), 2_000)?;
        *limit_hit |= found.limit_hit;
        let mut seen = HashSet::new();
        for m in found.matches {
            let path = m.location.path;
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(text) = memo.read(project, &path) else {
                continue;
            };
            let (_, found_classes) = scan_text(&path, &text);
            for info in found_classes {
                classes.entry(info.name.clone()).or_insert(info);
            }
        }
    }
    Ok(())
}

/// 从接口继承注解与参数描述；控制器本身覆写的方法优先，避免产生两份路由。
fn inherit_interface_apis(apis: &mut Vec<Api>, classes: &HashMap<String, ClassInfo>) {
    let controllers: Vec<&ClassInfo> = classes
        .values()
        .filter(|info| info.controller && !info.is_interface)
        .collect();
    for controller in controllers {
        let mut seen_interfaces = HashSet::new();
        let mut inherited_names = controller.method_names.clone();
        let mut pending: Vec<String> = controller.interfaces.clone();
        while let Some(name) = pending.pop() {
            let Some(parent) = classes
                .get(simple_name(&name))
                .filter(|info| info.package == controller.package)
                .or_else(|| find_class(classes, &name))
            else {
                continue;
            };
            if !parent.is_interface || !seen_interfaces.insert(parent.name.clone()) {
                continue;
            }
            pending.extend(parent.interfaces.iter().cloned());
            for method in &parent.methods {
                if method.ignored || !inherited_names.insert(method.name.clone()) {
                    continue;
                }
                let mut inherited = method.clone();
                // 父接口方法路径按 Controller 的类级路径拼接，导航仍指向真实声明处。
                inherited.path = join_path(&controller.base_path, &method.path);
                inherited.alt_paths = method
                    .alt_paths
                    .iter()
                    .map(|path| join_path(&controller.base_path, path))
                    .collect();
                inherited.base_path = join_path(&controller.base_path, &method.base_path);
                inherited.class_name = controller.name.clone();
                inherited.package = controller.package.clone();
                apis.push(inherited);
            }
        }
    }
}

/// 单次扫描内的源码内存缓存：同一文件（Controller 既收集常量又解析接口，
/// DTO 还可能被多轮 resolve 重复读取）只通过 host 读一次。
struct SourceMemo {
    texts: HashMap<String, Option<String>>,
}

impl SourceMemo {
    fn new() -> Self {
        Self {
            texts: HashMap::new(),
        }
    }

    fn read(&mut self, project: &Project, path: &str) -> Option<String> {
        if let Some(cached) = self.texts.get(path) {
            return cached.clone();
        }
        let text = project.read_file(path).ok();
        self.texts.insert(path.to_string(), text.clone());
        text
    }
}

// ===== 扫描结果持久缓存 =====
// 中大型项目一次扫描要读、解析成百上千个 Java 文件。结果按「项目根 + generation +
// 相关设置」落在插件 storage 里（单槽，后写覆盖），命中时零文件读取直接返回。
// generation 随磁盘文件增删改递增；未保存的编辑器修改不会提升它，所以命中前
// 还要查一遍脏的 Java/Kotlin 编辑器，有就重扫。
const CACHE_KEY: &str = "scanCache";
const CACHE_FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct ScanCache {
    format: u32,
    root: String,
    generation: u64,
    max_files: usize,
    mappings: String,
    outcome: ScanOutcome,
}

fn scan_mappings() -> String {
    host::setting_string("annotationMappings").unwrap_or_default()
}

/// 有未保存的 Java/Kotlin 编辑器时不能信缓存：read_file 会优先给未保存内容，
/// 而 generation 只在磁盘文件变化时递增。
fn has_dirty_sources() -> bool {
    match host::open_editors() {
        Ok(editors) => editors
            .iter()
            .any(|e| e.dirty && (e.path.ends_with(".java") || e.path.ends_with(".kt"))),
        // 拿不到编辑器列表（非窗口上下文 / 未授权）时宁可不走缓存。
        Err(_) => true,
    }
}

fn load_cached(
    root: &str,
    generation: u64,
    max_files: usize,
    mappings: &str,
) -> Option<ScanOutcome> {
    if has_dirty_sources() {
        return None;
    }
    let raw = host::storage::get(CACHE_KEY).ok().flatten()?;
    let cache: ScanCache = serde_json::from_str(&raw).ok()?;
    if cache.format != CACHE_FORMAT
        || cache.root != root
        || cache.generation != generation
        || cache.max_files != max_files
        || cache.mappings != mappings
    {
        return None;
    }
    let mut outcome = cache.outcome;
    outcome.cached = true;
    Some(outcome)
}

fn store_cache(
    root: &str,
    generation: u64,
    max_files: usize,
    mappings: &str,
    outcome: &ScanOutcome,
) {
    let cache = ScanCache {
        format: CACHE_FORMAT,
        root: root.to_string(),
        generation,
        max_files,
        mappings: mappings.to_string(),
        outcome: outcome.clone(),
    };
    let Ok(raw) = serde_json::to_string(&cache) else {
        return;
    };
    // 写失败（例如超过 storage 配额）只是下次重扫，不影响本次结果。
    let _ = host::storage::set(CACHE_KEY, &raw);
}

/// 扫描整个项目，返回接口和 DTO 字段表。命中缓存时直接返回上次结果。
pub fn scan_project(project: &Project, max_files: usize) -> Result<ScanOutcome, Error> {
    let root = project.root().ok();
    let generation = project.generation().ok();
    let mappings = scan_mappings();
    if let (Some(root), Some(generation)) = (root.as_deref(), generation) {
        if let Some(outcome) = load_cached(root, generation, max_files, &mappings) {
            return Ok(outcome);
        }
    }
    let mut outcome = scan_project_uncached(project, max_files)?;
    outcome.cached = false;
    // 扫描期间文件又变了就不写缓存，免得把半截状态当成某个 generation 的结果。
    if let (Some(root), Some(generation)) = (root.as_deref(), generation) {
        if project.generation().ok() == Some(generation) {
            store_cache(root, generation, max_files, &mappings, &outcome);
        }
    }
    Ok(outcome)
}

fn scan_project_uncached(project: &Project, max_files: usize) -> Result<ScanOutcome, Error> {
    let task = host::begin_task("API Search: 扫描接口", true);
    task.report(0, None, Some("正在查找 Controller…"));

    let mut files: Vec<String> = Vec::new();
    let mut limit_hit = false;
    if let Ok(found) = project.search_text(&controller_query(), 10_000) {
        let mut seen = HashSet::new();
        for m in &found.matches {
            if seen.insert(m.location.path.clone()) {
                files.push(m.location.path.clone());
            }
        }
        limit_hit = found.limit_hit;
    }
    // 检索不可用或索引还没建好时结果是空的，这时退回遍历：
    // 上限压到能扫完的量级，宁可慢一点也不能让接口树空着。
    if files.is_empty() {
        let cap = max_files.min(3_000);
        let mut all = project.find_files("**/*.java", cap as u32)?;
        let kt = project.find_files("**/*.kt", cap as u32)?;
        all.extend(kt);
        limit_hit = all.len() >= cap;
        files = all;
    }
    // 命中数超上限时先截断，宁可少扫也不要卡死整个调用
    let truncated = files.len() > max_files;
    files.truncate(max_files);

    // 路径常量常单独放在 ApiPaths 之类的小文件里，先把项目内的常量收齐，
    // 否则 `@GetMapping(ApiPaths.USER)` 会退化成空路径。
    let mut memo = SourceMemo::new();
    let constants = collect_constants(project, &files, &task, &mut memo);
    let (mut apis, mut classes) = scan_files_with_memo(project, &files, Some(&task), &constants, &mut memo);
    limit_hit |= truncated;
    // 扫描时还没找到的常量引用，这里用完整常量表再补一次
    for api in &mut apis {
        if let Some(r) = &api.path_ref {
            if let Some(value) = constants.get(r) {
                // 类上的 `@RequestMapping("/api")` 前缀已经在解析时拼好，
                // 这里只补方法路径，不能把基路径覆盖掉。
                api.path = join_path(&api.base_path, value);
            }
        }
    }
    task.report(0, None, Some("正在解析请求体字段…"));
    resolve_classes(project, &apis, &mut classes, &mut limit_hit, &mut memo)?;
    // 精简版不解析依赖 Jar 中的 DTO；搜索跳转只需要接口路径与注释。
    let jar_classes = 0;
    inherit_interface_apis(&mut apis, &classes);

    // `@ApiIgnore` / `@Hidden` 的接口不上树，也不参与上传
    apis.retain(|a| !a.ignored);
    // 同一方法多路径展开后，和别处声明的同方法同路径合并，避免重复上传
    let mut seen = HashSet::new();
    // 多模块项目里不同模块可能有同包同名 Controller，去重必须带上文件，
    // 否则其中一个接口会被静默吞掉。
    apis.retain(|a| {
        seen.insert(format!(
            "{} {} {} {}",
            a.method, a.path, a.class_name, a.file
        ))
    });
    apis.sort_by(|a, b| a.class_name.cmp(&b.class_name).then(a.path.cmp(&b.path)));
    Ok(ScanOutcome {
        apis,
        classes,
        files: files.len(),
        limit_hit,
        jar_classes,
        cached: false,
    })
}

/// 收集项目内所有 Java 文件的字符串常量。
/// 常量类通常不在 Controller 列表里，所以这里单独按文件名找 `*Paths*`、
/// `*Const*`、`*Constant*`，再补一遍 Controller 文件自身。
fn collect_constants(
    project: &Project,
    controllers: &[String],
    task: &Task,
    memo: &mut SourceMemo,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut files: Vec<String> = controllers.to_vec();
    // 去重走集合，别在几千个命中里用 Vec::contains 做 O(n²)。
    let mut seen: HashSet<String> = controllers.iter().cloned().collect();
    if let Ok(found) = project.search_text(
        &TextQuery {
            pattern: r"(?:static\s+final\s+String|const\s+val)".into(),
            regex: true,
            case_sensitive: true,
            include: vec!["*.java".into(), "*.kt".into()],
            ..Default::default()
        },
        3_000,
    ) {
        for m in found.matches {
            if seen.insert(m.location.path.clone()) {
                files.push(m.location.path);
            }
        }
    }
    for (i, f) in files.iter().enumerate() {
        if task.is_cancelled() {
            break;
        }
        task.report(
            i as u32,
            Some(files.len() as u32),
            Some("正在收集路径常量…"),
        );
        let Some(text) = memo.read(project, f) else {
            continue;
        };
        out.extend(scan_constants(&text));
    }
    out
}

/// 类名可能在源码里写成 `Query`、也可能被引用成 `FirewallForms.Query`，
/// 两种键都要能查到，否则内部类继承来的字段会整段丢掉。
pub(crate) fn find_class<'a>(
    classes: &'a HashMap<String, ClassInfo>,
    name: &str,
) -> Option<&'a ClassInfo> {
    let name = name.trim().trim_end_matches('?').trim_end_matches("[]");
    if let Some(info) = classes.get(name) {
        return Some(info);
    }
    let simple = simple_name(name);
    classes.get(simple).or_else(|| {
        let suffix = format!(".{simple}");
        classes
            .iter()
            .find(|(k, _)| k.ends_with(&suffix))
            .map(|(_, v)| v)
    })
}

/// 是否包含父类字段。官方有「出入参是否包含父类属性」开关，
/// 默认包含，关掉后只取本类声明的字段。
pub fn include_parent_field() -> bool {
    !matches!(
        host::setting_string("paramHasParentField")
            .as_deref()
            .map(str::trim),
        Some("0") | Some("false") | Some("关闭")
    )
}

/// 接口 `@RequestBody` 参数对应的数据字段；类型在项目里找不到时返回空。
pub fn body_fields<'a>(api: &Api, classes: &'a HashMap<String, ClassInfo>) -> Vec<&'a Field> {
    let Some(body) = api.params.iter().find(|p| p.kind == ParamKind::Body) else {
        return Vec::new();
    };
    type_fields(&body.ty, classes)
}

/// 某类型的可展开字段（含父类），用于响应模型预览和文档展示。
pub fn type_fields<'a>(ty: &str, classes: &'a HashMap<String, ClassInfo>) -> Vec<&'a Field> {
    let ty = ty.trim();
    // 去掉 List<X> / Result<X> 之类的外层，尽量拿到真正的字段类
    let inner = ty
        .split('<')
        .nth(1)
        .and_then(|s| s.split('>').next())
        .unwrap_or(ty);
    let inner = inner
        .trim()
        .trim_end_matches('?')
        .trim_start_matches("out ")
        .trim_start_matches("in ");
    let info = find_class(classes, inner).or_else(|| find_class(classes, ty));
    let Some(info) = info else { return Vec::new() };
    let mut out: Vec<&Field> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cur = Some(info);
    // 分页基类常把 pageNum/pageSize 放在父类里，最多向上追三层防止循环继承
    let with_parent = include_parent_field();
    while let Some(c) = cur {
        if !seen.insert(c.name.as_str()) {
            break;
        }
        for f in &c.fields {
            if f.is_data() && !out.iter().any(|x| x.name == f.name) {
                out.push(f);
            }
        }
        // 不含父类属性时，到本类字段取完就停。
        let next = c.parent.as_ref().and_then(|p| find_class(classes, p));
        if !with_parent {
            break;
        }
        cur = next;
    }
    out
}

/// 某类型展开后的示例 JSON（含嵌套对象/数组），用于响应模型预览。
pub fn type_value(ty: &str, classes: &HashMap<String, ClassInfo>) -> serde_json::Value {
    // Result<T> / ResponseEntity<T> 这类响应包装取真实载荷类型展开
    let target = ty
        .split('<')
        .nth(1)
        .and_then(|s| s.split('>').next())
        .unwrap_or(ty)
        .trim()
        .trim_end_matches('?')
        .trim_start_matches("out ")
        .trim_start_matches("in ");
    let mut flat = Vec::new();
    expand_type(target, classes, 0, &mut flat)
}

/// 递归展开请求体：对象继续取字段，数组取元素类型，最多 4 层。
/// 返回 `(示例 JSON, 扁平字段列表)`，供上传报文和调试台共用。
pub fn body_schema(
    api: &Api,
    classes: &HashMap<String, ClassInfo>,
) -> (serde_json::Value, Vec<(String, Field)>) {
    let Some(body) = api.params.iter().find(|p| p.kind == ParamKind::Body) else {
        return (serde_json::Value::Object(Default::default()), Vec::new());
    };
    let mut flat = Vec::new();
    let value = expand_type(&body.ty, classes, 0, &mut flat);
    (value, flat)
}

/// 展开类型时是否带上父类字段，和「是否包含父类属性」设置保持一致。
fn expand_type_with(
    ty: &str,
    classes: &HashMap<String, ClassInfo>,
    depth: usize,
    flat: &mut Vec<(String, Field)>,
    with_parent: bool,
) -> serde_json::Value {
    let t = ty.trim().trim_end_matches('?');
    let lower = t.to_ascii_lowercase();
    if depth >= 4 {
        return serde_json::Value::Null;
    }
    // 集合必须排在原始类型前判断：`List<String>` 也包含 string，
    // 先命中字符串会把整个数组/对象示例压成单值。
    if lower.contains("list")
        || lower.contains("set")
        || lower.contains("array")
        || lower.ends_with("[]")
    {
        let inner = t
            .split('<')
            .nth(1)
            .and_then(|s| s.split('>').next())
            .unwrap_or_else(|| t.trim_end_matches("[]"));
        let inner = inner
            .trim()
            .trim_end_matches('?')
            .trim_start_matches("out ")
            .trim_start_matches("in ");
        let item = expand_type_with(inner, classes, depth + 1, flat, with_parent);
        return serde_json::Value::Array(vec![item]);
    }
    if lower.starts_with("map") || lower.contains("map<") {
        return serde_json::Value::Object(Default::default());
    }
    if lower.contains("string") || lower.contains("char") {
        return serde_json::Value::String(String::new());
    }
    if lower.contains("bool") {
        return serde_json::Value::Bool(false);
    }
    if lower.contains("int")
        || lower.contains("long")
        || lower.contains("short")
        || lower.contains("bigdecimal")
        || lower.contains("double")
        || lower.contains("float")
    {
        return serde_json::Value::from(0);
    }
    let Some(info) = find_class(classes, t) else {
        return serde_json::Value::Null;
    };
    let mut obj = serde_json::Map::new();
    let mut seen = HashSet::new();
    let mut cur = Some(info);
    while let Some(c) = cur {
        if !seen.insert(c.name.as_str()) {
            break;
        }
        for f in &c.fields {
            if !f.is_data() || f.deprecated {
                continue;
            }
            if obj.contains_key(&f.name) {
                continue;
            }
            let v = expand_type_with(&f.ty, classes, depth + 1, flat, with_parent);
            obj.insert(f.name.clone(), v);
            flat.push((f.name.clone(), f.clone()));
        }
        let next = c.parent.as_ref().and_then(|p| find_class(classes, p));
        if !with_parent {
            break;
        }
        cur = next;
    }
    serde_json::Value::Object(obj)
}

/// 展开一个类型；`depth` 控制递归层数，避免自引用 DTO 无限展开。
fn expand_type(
    ty: &str,
    classes: &HashMap<String, ClassInfo>,
    depth: usize,
    flat: &mut Vec<(String, Field)>,
) -> serde_json::Value {
    expand_type_with(ty, classes, depth, flat, include_parent_field())
}
