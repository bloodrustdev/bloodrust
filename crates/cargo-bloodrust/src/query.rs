//! `cargo bloodrust query`: fast AST-backed workspace inspection for coding agents.

use crate::audit::{line_of as audit_line_of, sanitize_source};
use crate::json::Json;
use crate::recheck::{load_workspace, owning_crate, CrateInfo, WorkspaceModel};
use crate::slim::parse_lock;
use crate::toml::{self, Table, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{
    FnArg, ForeignItem, ImplItem, ImplItemFn, ItemConst, ItemEnum, ItemFn, ItemImpl, ItemMod, ItemStatic, ItemStruct,
    ItemTrait, ItemType, Path as SynPath, ReturnType, Signature, StaticMutability, TraitItemFn, Type, Visibility,
};

pub const QUERY_SCHEMA: &str = "bloodrust-query/v1";

#[derive(Debug, Clone)]
pub struct QueryOptions {
    pub path: PathBuf,
    pub json: bool,
}

impl Default for QueryOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            json: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Fn,
    Struct,
    Enum,
    Trait,
    Impl,
    Mod,
    Const,
    Type,
}

impl SymbolKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "fn" => Some(Self::Fn),
            "struct" => Some(Self::Struct),
            "enum" => Some(Self::Enum),
            "trait" => Some(Self::Trait),
            "impl" => Some(Self::Impl),
            "mod" => Some(Self::Mod),
            "const" => Some(Self::Const),
            "type" => Some(Self::Type),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Fn => "fn",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Trait => "trait",
            Self::Impl => "impl",
            Self::Mod => "mod",
            Self::Const => "const",
            Self::Type => "type",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolRow {
    pub crate_name: String,
    pub name: String,
    pub kind: SymbolKind,
    pub file: String,
    pub line: usize,
    pub vis: String,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplRow {
    pub crate_name: String,
    pub kind: &'static str,
    pub target: String,
    pub file: String,
    pub line: usize,
    pub methods: Vec<ImplMethod>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplMethod {
    pub name: String,
    pub line: usize,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsafeRow {
    pub kind: &'static str,
    pub file: String,
    pub line: usize,
    pub item: String,
    pub safety_comment: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerRow {
    pub file: String,
    pub line: usize,
    pub enclosing: String,
    pub context: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepEdge {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone)]
pub struct DepsReport {
    pub crates: Vec<String>,
    pub edges: Vec<DepEdge>,
    pub external_crates: usize,
}

fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn line_of_source(_source: &str, span: impl Spanned) -> usize {
    span.span().start().line
}

fn vis_label(vis: &Visibility) -> String {
    match vis {
        Visibility::Public(_) => "pub".into(),
        Visibility::Restricted(r) => {
            if r.path.is_ident("crate") {
                "pub(crate)".into()
            } else if r.path.is_ident("super") {
                "pub(super)".into()
            } else {
                format!("pub({})", path_tail(&r.path))
            }
        }
        Visibility::Inherited => "private".into(),
    }
}

fn path_tail(path: &SynPath) -> String {
    path.segments
        .last()
        .map(|s| s.ident.to_string())
        .unwrap_or_else(|| path_to_string(path))
}

fn path_to_string(path: &SynPath) -> String {
    let mut out = String::new();
    for (i, seg) in path.segments.iter().enumerate() {
        if i > 0 {
            out.push_str("::");
        }
        out.push_str(&seg.ident.to_string());
    }
    out
}

fn type_tail(ty: &Type) -> String {
    match ty {
        Type::Path(tp) => path_tail(&tp.path),
        Type::Reference(r) => {
            let mut out = String::from("&");
            if r.mutability.is_some() {
                out.push_str("mut ");
            }
            out.push_str(&type_tail(&r.elem));
            out
        }
        Type::Slice(s) => format!("[{}]", type_tail(&s.elem)),
        Type::Tuple(t) => {
            if t.elems.is_empty() {
                String::from("()")
            } else {
                let inner: Vec<String> = t.elems.iter().map(type_tail).collect();
                format!("({})", inner.join(", "))
            }
        }
        _ => String::from("…"),
    }
}

fn compact_fn_sig(sig: &Signature) -> String {
    let mut out = String::new();
    if sig.constness.is_some() {
        out.push_str("const ");
    }
    if sig.asyncness.is_some() {
        out.push_str("async ");
    }
    if sig.unsafety.is_some() {
        out.push_str("unsafe ");
    }
    out.push_str("fn ");
    out.push_str(&sig.ident.to_string());
    out.push('(');
    let mut first = true;
    for arg in &sig.inputs {
        match arg {
            FnArg::Receiver(_) => {
                if !first {
                    out.push_str(", ");
                }
                out.push_str("&self");
                first = false;
            }
            FnArg::Typed(pat) => {
                if !first {
                    out.push_str(", ");
                }
                let name = match pat.pat.as_ref() {
                    syn::Pat::Ident(id) => id.ident.to_string(),
                    _ => "_".into(),
                };
                out.push_str(&name);
                out.push_str(": ");
                out.push_str(&type_tail(&pat.ty));
                first = false;
            }
        }
    }
    out.push(')');
    if let ReturnType::Type(_, ty) = &sig.output {
        out.push_str(" -> ");
        out.push_str(&type_tail(ty));
    }
    out
}

fn collect_rs_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        children.sort();
        for path in children.into_iter().rev() {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name == "target" || name == ".git" || name == "node_modules" {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

struct IndexCtx<'a> {
    root: &'a Path,
    model: &'a WorkspaceModel,
    crate_filter: Option<&'a str>,
    kind_filter: Option<SymbolKind>,
    pub_only: bool,
    filter: Option<&'a str>,
    symbols: Vec<SymbolRow>,
    impls: Vec<ImplRow>,
}

impl IndexCtx<'_> {
    fn crate_for_rel(&self, rel: &str) -> String {
        owning_crate(self.model, rel)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| String::from("(unknown)"))
    }

    fn keep_crate(&self, name: &str) -> bool {
        self.crate_filter.map_or(true, |f| f == name)
    }

    fn keep_name(&self, name: &str) -> bool {
        if let Some(f) = self.filter {
            if !name.contains(f) {
                return false;
            }
        }
        true
    }

    fn ingest_file(&mut self, path: &Path, source: &str, file_ast: &syn::File) {
        let rel = rel_path(self.root, path);
        let crate_name = self.crate_for_rel(&rel);
        if !self.keep_crate(&crate_name) {
            return;
        }
        let mut visitor = FileIndexVisitor {
            ctx: self,
            source,
            file: rel.clone(),
            crate_name,
            mod_path: Vec::new(),
        };
        visitor.visit_file(file_ast);
    }
}

struct FileIndexVisitor<'a, 'b> {
    ctx: &'a mut IndexCtx<'b>,
    source: &'a str,
    file: String,
    crate_name: String,
    mod_path: Vec<String>,
}

impl FileIndexVisitor<'_, '_> {
    fn push_symbol(&mut self, name: &str, kind: SymbolKind, line: usize, vis: &Visibility, sig: String) {
        if self.ctx.kind_filter.is_some_and(|k| k != kind) {
            return;
        }
        if self.ctx.pub_only && !matches!(vis, Visibility::Public(_)) {
            return;
        }
        if !self.ctx.keep_name(name) {
            return;
        }
        self.ctx.symbols.push(SymbolRow {
            crate_name: self.crate_name.clone(),
            name: name.to_owned(),
            kind,
            file: self.file.clone(),
            line,
            vis: vis_label(vis),
            sig,
        });
    }
}

impl<'ast> Visit<'ast> for FileIndexVisitor<'_, '_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        let name = node.ident.to_string();
        let line = line_of_source(self.source, node.span());
        let sig = if node.content.is_some() {
            format!("mod {name} {{ ... }}")
        } else {
            format!("mod {name};")
        };
        self.push_symbol(&name, SymbolKind::Mod, line, &node.vis, sig);
        if let Some((_, items)) = &node.content {
            self.mod_path.push(name);
            for item in items {
                self.visit_item(item);
            }
            self.mod_path.pop();
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        let line = line_of_source(self.source, node.span());
        let sig = compact_fn_sig(&node.sig);
        self.push_symbol(&node.sig.ident.to_string(), SymbolKind::Fn, line, &node.vis, sig);
    }

    fn visit_item_struct(&mut self, node: &'ast ItemStruct) {
        let line = line_of_source(self.source, node.span());
        let sig = format!(
            "struct {}",
            type_generics_suffix(&node.ident.to_string(), &node.generics)
        );
        self.push_symbol(&node.ident.to_string(), SymbolKind::Struct, line, &node.vis, sig);
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        let line = line_of_source(self.source, node.span());
        let sig = format!("enum {}", type_generics_suffix(&node.ident.to_string(), &node.generics));
        self.push_symbol(&node.ident.to_string(), SymbolKind::Enum, line, &node.vis, sig);
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        let line = line_of_source(self.source, node.span());
        let sig = format!(
            "trait {}",
            type_generics_suffix(&node.ident.to_string(), &node.generics)
        );
        self.push_symbol(&node.ident.to_string(), SymbolKind::Trait, line, &node.vis, sig);
    }

    fn visit_item_type(&mut self, node: &'ast ItemType) {
        let line = line_of_source(self.source, node.span());
        let sig = format!("type {} = {}", node.ident, type_tail(&node.ty));
        self.push_symbol(&node.ident.to_string(), SymbolKind::Type, line, &node.vis, sig);
    }

    fn visit_item_const(&mut self, node: &'ast ItemConst) {
        let line = line_of_source(self.source, node.span());
        let sig = format!("const {}: {}", node.ident, type_tail(&node.ty));
        self.push_symbol(&node.ident.to_string(), SymbolKind::Const, line, &node.vis, sig);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let line = line_of_source(self.source, node.span());
        let self_name = impl_self_name(node);
        let trait_name = node.trait_.as_ref().map(|(_, path, _)| path_tail(path));
        let (kind, target) = if let Some(ref t) = trait_name {
            ("trait_impl", format!("{self_name} impl {t}"))
        } else {
            ("inherent", self_name.clone())
        };
        let mut methods = Vec::new();
        for item in &node.items {
            if let ImplItem::Fn(f) = item {
                methods.push(ImplMethod {
                    name: f.sig.ident.to_string(),
                    line: line_of_source(self.source, f.span()),
                    sig: compact_fn_sig(&f.sig),
                });
            }
        }
        let impl_label = trait_name
            .as_ref()
            .map(|t| format!("impl {t} for {self_name}"))
            .unwrap_or_else(|| format!("impl {self_name}"));
        let impl_matches_filter = self.ctx.kind_filter.map_or(true, |k| k == SymbolKind::Impl)
            && (self.ctx.keep_name(&self_name) || trait_name.as_deref().is_some_and(|t| self.ctx.keep_name(t)));
        let impl_vis_public = !self.ctx.pub_only
            || node
                .items
                .iter()
                .any(|i| matches!(i, ImplItem::Fn(f) if matches!(f.vis, Visibility::Public(_))));
        if impl_matches_filter && impl_vis_public {
            self.ctx.symbols.push(SymbolRow {
                crate_name: self.crate_name.clone(),
                name: impl_label.clone(),
                kind: SymbolKind::Impl,
                file: self.file.clone(),
                line,
                vis: String::from("impl"),
                sig: impl_label.clone(),
            });
        }
        if self.ctx.filter.is_none()
            || self
                .ctx
                .filter
                .is_some_and(|f| target.contains(f) || impl_label.contains(f))
        {
            self.ctx.impls.push(ImplRow {
                crate_name: self.crate_name.clone(),
                kind,
                target: impl_label,
                file: self.file.clone(),
                line,
                methods,
            });
        }
    }
}

fn type_generics_suffix(name: &str, generics: &syn::Generics) -> String {
    if generics.params.is_empty() {
        name.to_owned()
    } else {
        format!("{name}<{}>", generics.params.len())
    }
}

fn impl_self_name(item: &ItemImpl) -> String {
    match item.self_ty.as_ref() {
        Type::Path(tp) => path_tail(&tp.path),
        other => type_tail(other),
    }
}

fn build_index<'a>(
    root: &'a Path,
    model: &'a WorkspaceModel,
    crate_filter: Option<&'a str>,
    kind_filter: Option<SymbolKind>,
    pub_only: bool,
    filter: Option<&'a str>,
) -> IndexCtx<'a> {
    let mut ctx = IndexCtx {
        root,
        model,
        crate_filter,
        kind_filter,
        pub_only,
        filter,
        symbols: Vec::new(),
        impls: Vec::new(),
    };
    for path in collect_rs_files(root) {
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(file_ast) = syn::parse_file(&source) else {
            continue;
        };
        ctx.ingest_file(&path, &source, &file_ast);
    }
    ctx.symbols
        .sort_by(|a, b| (&a.file, a.line, &a.name).cmp(&(&b.file, b.line, &b.name)));
    ctx.impls.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    ctx
}

fn has_safety_comment(lines: &[&str], line_index: usize) -> bool {
    let start = line_index.saturating_sub(3);
    let end = (line_index + 1).min(lines.len().saturating_sub(1));
    let mut idx = start;
    while idx <= end {
        let line = lines[idx];
        if let Some(pos) = line.find("//") {
            let comment = line[pos + 2..].trim_start();
            if comment.starts_with("SAFETY:") {
                return true;
            }
        }
        idx += 1;
    }
    false
}

struct UnsafeVisitor<'a> {
    source: &'a str,
    lines: &'a [&'a str],
    file: &'a str,
    item_stack: Vec<String>,
    rows: Vec<UnsafeRow>,
}

impl UnsafeVisitor<'_> {
    fn push(&mut self, kind: &'static str, line: usize, needs_safety: bool) {
        let item = self
            .item_stack
            .last()
            .cloned()
            .unwrap_or_else(|| String::from("<module>"));
        self.rows.push(UnsafeRow {
            kind,
            file: self.file.to_owned(),
            line,
            item,
            safety_comment: !needs_safety || has_safety_comment(self.lines, line.saturating_sub(1)),
        });
    }
}

impl<'ast> Visit<'ast> for UnsafeVisitor<'_> {
    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        let name = format!("fn {}", node.sig.ident);
        self.item_stack.push(name.clone());
        if node.sig.unsafety.is_some() {
            let line = line_of_source(self.source, node.span());
            self.push("unsafe_fn", line, true);
        }
        syn::visit::visit_item_fn(self, node);
        self.item_stack.pop();
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        let name = format!("trait {}", node.ident);
        self.item_stack.push(name);
        if node.unsafety.is_some() {
            let line = line_of_source(self.source, node.span());
            self.push("unsafe_trait", line, true);
        }
        syn::visit::visit_item_trait(self, node);
        self.item_stack.pop();
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        let label = impl_self_name(node);
        let name = node
            .trait_
            .as_ref()
            .map(|(_, path, _)| format!("impl {} for {}", path_tail(path), label))
            .unwrap_or_else(|| format!("impl {label}"));
        self.item_stack.push(name);
        if node.unsafety.is_some() {
            let line = line_of_source(self.source, node.span());
            self.push("unsafe_impl", line, true);
        }
        syn::visit::visit_item_impl(self, node);
        self.item_stack.pop();
    }

    fn visit_item_static(&mut self, node: &'ast ItemStatic) {
        let name = format!("static {}", node.ident);
        self.item_stack.push(name);
        if matches!(node.mutability, StaticMutability::Mut(_)) {
            let line = line_of_source(self.source, node.span());
            self.push("static_mut", line, true);
        }
        syn::visit::visit_item_static(self, node);
        self.item_stack.pop();
    }

    fn visit_item_foreign_mod(&mut self, node: &'ast syn::ItemForeignMod) {
        let line = line_of_source(self.source, node.span());
        self.push("extern_block", line, false);
        for item in &node.items {
            if let ForeignItem::Fn(f) = item {
                let fl = line_of_source(self.source, f.span());
                self.push("extern_fn", fl, false);
            }
        }
    }

    fn visit_expr_unsafe(&mut self, node: &'ast syn::ExprUnsafe) {
        let line = line_of_source(self.source, node.unsafe_token.span);
        self.push("unsafe_block", line, true);
        syn::visit::visit_expr_unsafe(self, node);
    }
}

fn collect_unsafe(root: &Path) -> Vec<UnsafeRow> {
    let mut rows = Vec::new();
    for path in collect_rs_files(root) {
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(file_ast) = syn::parse_file(&source) else {
            continue;
        };
        let rel = rel_path(root, &path);
        let lines: Vec<&str> = source.lines().collect();
        let mut visitor = UnsafeVisitor {
            source: &source,
            lines: &lines,
            file: &rel,
            item_stack: Vec::new(),
            rows: Vec::new(),
        };
        visitor.visit_file(&file_ast);
        rows.extend(visitor.rows);
    }
    rows.sort_by(|a, b| (&a.file, a.line, &a.kind).cmp(&(&b.file, b.line, &b.kind)));
    rows
}

#[derive(Debug, Clone)]
struct FnRange {
    name: String,
    start: usize,
    end: usize,
}

fn fn_ranges_for_file(source: &str, file_ast: &syn::File) -> Vec<FnRange> {
    struct Collector<'a> {
        source: &'a str,
        stack: Vec<String>,
        out: Vec<FnRange>,
    }
    impl<'ast> Visit<'ast> for Collector<'_> {
        fn visit_item_fn(&mut self, node: &'ast ItemFn) {
            let start = line_of_source(self.source, node.span());
            let name = if self.stack.is_empty() {
                format!("fn {}", node.sig.ident)
            } else {
                format!("{}::fn {}", self.stack.join("::"), node.sig.ident)
            };
            self.stack.push(node.sig.ident.to_string());
            syn::visit::visit_item_fn(self, node);
            let end = line_of_source(self.source, node.span());
            self.stack.pop();
            self.out.push(FnRange { name, start, end });
        }
        fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
            let start = line_of_source(self.source, node.span());
            let name = format!("impl::fn {}", node.sig.ident);
            syn::visit::visit_impl_item_fn(self, node);
            let end = line_of_source(self.source, node.span());
            self.out.push(FnRange { name, start, end });
        }
        fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
            let start = line_of_source(self.source, node.span());
            let name = format!("trait::fn {}", node.sig.ident);
            syn::visit::visit_trait_item_fn(self, node);
            let end = line_of_source(self.source, node.span());
            self.out.push(FnRange { name, start, end });
        }
    }
    let mut collector = Collector {
        source,
        stack: Vec::new(),
        out: Vec::new(),
    };
    collector.visit_file(file_ast);
    collector.out
}

fn enclosing_fn(ranges: &[FnRange], line: usize) -> String {
    let mut best: Option<&FnRange> = None;
    for range in ranges {
        if range.start <= line && line <= range.end {
            let replace = best.map_or(true, |b| range.start >= b.start);
            if replace {
                best = Some(range);
            }
        }
    }
    best.map(|b| b.name.clone())
        .unwrap_or_else(|| String::from("<toplevel>"))
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn find_callers(root: &Path, symbol: &str) -> Vec<CallerRow> {
    let mut rows = Vec::new();
    let needle = symbol.as_bytes();
    for path in collect_rs_files(root) {
        let Ok(source) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(file_ast) = syn::parse_file(&source) else {
            continue;
        };
        let rel = rel_path(root, &path);
        let sanitized = sanitize_source(&source);
        let ranges = fn_ranges_for_file(&source, &file_ast);
        let bytes = sanitized.as_bytes();
        let lines: Vec<&str> = source.lines().collect();
        let mut i = 0usize;
        while i + needle.len() <= bytes.len() {
            if &bytes[i..i + needle.len()] == needle {
                let before_ok = i == 0 || !is_ident_byte(bytes[i - 1]);
                let after = i + needle.len();
                let after_ok = after >= bytes.len() || !is_ident_byte(bytes[after]);
                if before_ok && after_ok {
                    let line = audit_line_of(bytes, i);
                    let context = lines
                        .get(line.saturating_sub(1))
                        .map(|l| l.trim())
                        .unwrap_or("")
                        .chars()
                        .take(120)
                        .collect();
                    rows.push(CallerRow {
                        file: rel.clone(),
                        line,
                        enclosing: enclosing_fn(&ranges, line),
                        context,
                    });
                }
            }
            i += 1;
        }
    }
    rows.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    rows
}

fn workspace_dep_keys(manifest: &Table) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = manifest.get(section).and_then(Value::as_table) {
            for key in table.keys() {
                deps.insert(key.clone());
            }
        }
    }
    deps
}

fn load_manifest_table(root: &Path, krate: &CrateInfo) -> Option<Table> {
    let path = if krate.dir.is_empty() {
        root.join("Cargo.toml")
    } else {
        root.join(&krate.dir).join("Cargo.toml")
    };
    let text = fs::read_to_string(path).ok()?;
    toml::parse(&text).ok()
}

pub fn deps_report(root: &Path, crate_filter: Option<&str>) -> Result<DepsReport, String> {
    let model = load_workspace(root)?;
    let names: BTreeSet<String> = model.crates.iter().map(|c| c.name.clone()).collect();
    let mut edges = Vec::new();
    let mut external: BTreeSet<String> = BTreeSet::new();
    for krate in &model.crates {
        if crate_filter.is_some_and(|f| f != krate.name) {
            continue;
        }
        let Some(manifest) = load_manifest_table(root, krate) else {
            continue;
        };
        for dep in workspace_dep_keys(&manifest) {
            if names.contains(&dep) {
                edges.push(DepEdge {
                    from: krate.name.clone(),
                    to: dep,
                });
            } else {
                external.insert(dep);
            }
        }
    }
    edges.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
    let crates: Vec<String> = model
        .crates
        .iter()
        .map(|c| c.name.clone())
        .filter(|n| crate_filter.map_or(true, |f| f == n))
        .collect();
    Ok(DepsReport {
        crates,
        edges,
        external_crates: external.len(),
    })
}

fn lock_external_count(root: &Path) -> Option<usize> {
    let lock_path = root.join("Cargo.lock");
    let text = fs::read_to_string(lock_path).ok()?;
    let packages = parse_lock(&text);
    let mut names: BTreeSet<String> = BTreeSet::new();
    for pkg in packages {
        names.insert(pkg.name);
    }
    Some(names.len())
}

fn elapsed_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn print_timing(json: bool, ms: f64) {
    if !json {
        eprintln!("query: {ms:.1} ms");
    }
}

pub fn run_symbols(
    opts: &QueryOptions,
    crate_name: Option<&str>,
    kind: Option<SymbolKind>,
    pub_only: bool,
    filter: Option<&str>,
) -> i32 {
    let start = Instant::now();
    let model = match load_workspace(&opts.path) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let index = build_index(&opts.path, &model, crate_name, kind, pub_only, filter);
    let ms = elapsed_ms(start);
    if opts.json {
        println!(
            "{}",
            Json::object(vec![
                ("schema", Json::str(QUERY_SCHEMA)),
                ("cmd", Json::str("symbols")),
                ("ms", Json::Float(ms)),
                ("symbols", Json::Array(index.symbols.iter().map(symbol_json).collect())),
            ])
            .to_compact()
        );
    } else {
        for row in &index.symbols {
            println!(
                "{} {} {}:{} {} {}",
                row.crate_name,
                row.kind.as_str(),
                row.file,
                row.line,
                row.vis,
                row.sig
            );
        }
        print_timing(false, ms);
    }
    0
}

fn symbol_json(row: &SymbolRow) -> Json {
    Json::object(vec![
        ("crate", Json::str(row.crate_name.as_str())),
        ("kind", Json::str(row.kind.as_str())),
        ("name", Json::str(row.name.as_str())),
        ("file", Json::str(row.file.as_str())),
        ("line", Json::Uint(row.line as u64)),
        ("vis", Json::str(row.vis.as_str())),
        ("sig", Json::str(row.sig.as_str())),
    ])
}

pub fn run_impls(opts: &QueryOptions, target: &str) -> i32 {
    let start = Instant::now();
    let model = match load_workspace(&opts.path) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let index = build_index(&opts.path, &model, None, None, false, None);
    let hits: Vec<&ImplRow> = index
        .impls
        .iter()
        .filter(|row| row.target.contains(target) || impl_matches_target(row, target))
        .collect();
    let ms = elapsed_ms(start);
    if opts.json {
        println!(
            "{}",
            Json::object(vec![
                ("schema", Json::str(QUERY_SCHEMA)),
                ("cmd", Json::str("impls")),
                ("target", Json::str(target)),
                ("ms", Json::Float(ms)),
                ("impls", Json::Array(hits.iter().map(impl_json).collect())),
            ])
            .to_compact()
        );
    } else {
        for row in hits {
            println!("{} {}:{} {}", row.crate_name, row.file, row.line, row.target);
            for method in &row.methods {
                println!("  {}:{} {}", method.name, row.file, method.line);
            }
        }
        print_timing(false, ms);
    }
    0
}

fn impl_matches_target(row: &ImplRow, target: &str) -> bool {
    row.methods.iter().any(|m| m.name == target)
}

fn impl_json(row: &&ImplRow) -> Json {
    Json::object(vec![
        ("crate", Json::str(row.crate_name.as_str())),
        ("kind", Json::str(row.kind)),
        ("target", Json::str(row.target.as_str())),
        ("file", Json::str(row.file.as_str())),
        ("line", Json::Uint(row.line as u64)),
        (
            "methods",
            Json::Array(
                row.methods
                    .iter()
                    .map(|m| {
                        Json::object(vec![
                            ("name", Json::str(m.name.as_str())),
                            ("file", Json::str(row.file.as_str())),
                            ("line", Json::Uint(m.line as u64)),
                            ("sig", Json::str(m.sig.as_str())),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

pub fn run_unsafe(opts: &QueryOptions) -> i32 {
    let start = Instant::now();
    let rows = collect_unsafe(&opts.path);
    let ms = elapsed_ms(start);
    if opts.json {
        println!(
            "{}",
            Json::object(vec![
                ("schema", Json::str(QUERY_SCHEMA)),
                ("cmd", Json::str("unsafe")),
                ("ms", Json::Float(ms)),
                ("sites", Json::Array(rows.iter().map(unsafe_json).collect())),
            ])
            .to_compact()
        );
    } else {
        for row in &rows {
            let safety = if row.safety_comment { "SAFETY" } else { "no-SAFETY" };
            println!("{} {}:{} {} {}", row.kind, row.file, row.line, safety, row.item);
        }
        print_timing(false, ms);
    }
    0
}

fn unsafe_json(row: &UnsafeRow) -> Json {
    Json::object(vec![
        ("kind", Json::str(row.kind)),
        ("file", Json::str(row.file.as_str())),
        ("line", Json::Uint(row.line as u64)),
        ("item", Json::str(row.item.as_str())),
        ("safety_comment", Json::Bool(row.safety_comment)),
    ])
}

pub fn run_callers(opts: &QueryOptions, symbol: &str) -> i32 {
    let start = Instant::now();
    let rows = find_callers(&opts.path, symbol);
    let ms = elapsed_ms(start);
    if opts.json {
        println!(
            "{}",
            Json::object(vec![
                ("schema", Json::str(QUERY_SCHEMA)),
                ("cmd", Json::str("callers")),
                ("symbol", Json::str(symbol)),
                ("ms", Json::Float(ms)),
                ("refs", Json::Array(rows.iter().map(caller_json).collect())),
            ])
            .to_compact()
        );
    } else {
        for row in &rows {
            println!("{}:{} {} {}", row.file, row.line, row.enclosing, row.context);
        }
        print_timing(false, ms);
    }
    0
}

fn caller_json(row: &CallerRow) -> Json {
    Json::object(vec![
        ("file", Json::str(row.file.as_str())),
        ("line", Json::Uint(row.line as u64)),
        ("enclosing", Json::str(row.enclosing.as_str())),
        ("context", Json::str(row.context.as_str())),
    ])
}

pub fn run_deps(opts: &QueryOptions, crate_name: Option<&str>) -> i32 {
    let start = Instant::now();
    let report = match deps_report(&opts.path, crate_name) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let lock_total = lock_external_count(&opts.path);
    let ms = elapsed_ms(start);
    if opts.json {
        println!(
            "{}",
            Json::object(vec![
                ("schema", Json::str(QUERY_SCHEMA)),
                ("cmd", Json::str("deps")),
                ("ms", Json::Float(ms)),
                (
                    "crates",
                    Json::Array(report.crates.iter().map(|c| Json::str(c.as_str())).collect())
                ),
                (
                    "edges",
                    Json::Array(
                        report
                            .edges
                            .iter()
                            .map(|e| {
                                Json::object(vec![
                                    ("from", Json::str(e.from.as_str())),
                                    ("to", Json::str(e.to.as_str())),
                                ])
                            })
                            .collect()
                    ),
                ),
                ("external_dep_keys", Json::Uint(report.external_crates as u64)),
                ("lock_packages", Json::opt_u64(lock_total.map(|v| v as u64))),
            ])
            .to_compact()
        );
    } else {
        for edge in &report.edges {
            println!("{} -> {}", edge.from, edge.to);
        }
        println!(
            "external dependency keys (manifest): {}; lock packages: {}",
            report.external_crates,
            lock_total.map(|n| n.to_string()).unwrap_or_else(|| "?".into())
        );
        print_timing(false, ms);
    }
    0
}

pub const QUERY_HELP: &str = "\
cargo bloodrust query <subcommand> [options]

Fast AST-backed workspace inspection for coding agents (no full cargo check).

SUBCOMMANDS:
    symbols [--crate NAME] [--kind KIND] [--pub-only] [--filter SUBSTR] [--json]
    impls <TypeOrTrait> [--json]
    unsafe [--json]
    callers <symbol> [--json]
    deps [--crate NAME] [--json]

OPTIONS:
    --path DIR    Workspace directory (default: .)
    --json        Compact machine-readable JSON (bloodrust-query/v1)
";

pub fn run_query(args: &[String]) -> i32 {
    if args.is_empty() {
        print!("{QUERY_HELP}");
        return 0;
    }
    if matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print!("{QUERY_HELP}");
        return 0;
    }
    run_query_sub(args[0].as_str(), &args[1..])
}

fn query_usage(message: &str) -> i32 {
    eprintln!("error: {message}");
    eprintln!();
    eprint!("{QUERY_HELP}");
    2
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((flag, value)) => (flag, Some(value)),
        None => (arg, None),
    }
}

fn run_query_sub(sub: &str, args: &[String]) -> i32 {
    let mut opts = QueryOptions::default();
    let mut crate_name: Option<String> = None;
    let mut kind: Option<SymbolKind> = None;
    let mut pub_only = false;
    let mut filter: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();

    let mut idx = 0usize;
    while idx < args.len() {
        let arg = &args[idx];
        let (flag, inline) = split_flag(arg);
        if flag.starts_with('-') {
            match flag {
                "-h" | "--help" => {
                    print!("{QUERY_HELP}");
                    return 0;
                }
                "--path" | "--dir" => {
                    let value = match inline {
                        Some(v) => v.to_owned(),
                        None => {
                            idx += 1;
                            match args.get(idx) {
                                Some(v) => v.clone(),
                                None => return query_usage(&format!("option `{flag}` requires a value")),
                            }
                        }
                    };
                    opts.path = PathBuf::from(value);
                }
                "--json" => opts.json = true,
                "--crate" => {
                    let value = match inline {
                        Some(v) => v.to_owned(),
                        None => {
                            idx += 1;
                            match args.get(idx) {
                                Some(v) => v.clone(),
                                None => return query_usage("`--crate` requires a value"),
                            }
                        }
                    };
                    crate_name = Some(value);
                }
                "--kind" => {
                    let value = match inline {
                        Some(v) => v.to_owned(),
                        None => {
                            idx += 1;
                            match args.get(idx) {
                                Some(v) => v.clone(),
                                None => return query_usage("`--kind` requires a value"),
                            }
                        }
                    };
                    match SymbolKind::parse(&value) {
                        Some(k) => kind = Some(k),
                        None => return query_usage("`--kind` must be fn|struct|enum|trait|impl|mod|const|type"),
                    }
                }
                "--pub-only" => pub_only = true,
                "--filter" => {
                    let value = match inline {
                        Some(v) => v.to_owned(),
                        None => {
                            idx += 1;
                            match args.get(idx) {
                                Some(v) => v.clone(),
                                None => return query_usage("`--filter` requires a value"),
                            }
                        }
                    };
                    filter = Some(value);
                }
                other => return query_usage(&format!("unknown option `{other}`")),
            }
        } else {
            positional.push(arg.clone());
        }
        idx += 1;
    }

    match sub {
        "symbols" => run_symbols(&opts, crate_name.as_deref(), kind, pub_only, filter.as_deref()),
        "impls" => {
            let Some(target) = positional.first() else {
                return query_usage("`impls` requires <TypeOrTrait>");
            };
            run_impls(&opts, target)
        }
        "unsafe" => run_unsafe(&opts),
        "callers" => {
            let Some(symbol) = positional.first() else {
                return query_usage("`callers` requires <symbol>");
            };
            run_callers(&opts, symbol)
        }
        "deps" => run_deps(&opts, crate_name.as_deref()),
        other => query_usage(&format!("unknown query subcommand `{other}`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn write_temp_workspace() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bloodrust-query-fixture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("core/src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[workspace]\nmembers = [\"core\"]\nresolver = \"2\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("core/Cargo.toml"),
            "[package]\nname = \"core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nsyn = \"2\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("core/src/lib.rs"),
            "pub mod inner {\n    pub struct Widget { pub x: u32 }\n}\npub fn alpha() -> u32 { 1 }\n\
             pub fn beta() { let _ = alpha(); }\nunsafe fn no_comment() {}\n\n\n\n\
             // SAFETY: test\npub unsafe fn with_comment() {}\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn symbols_and_callers_on_fixture() {
        let dir = write_temp_workspace();
        let model = load_workspace(&dir).unwrap();
        let index = build_index(&dir, &model, None, None, false, Some("alpha"));
        assert!(index.symbols.iter().any(|s| s.name == "alpha"));
        let callers = find_callers(&dir, "alpha");
        assert!(callers.iter().any(|c| c.enclosing.contains("beta")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deps_report_counts_external() {
        let dir = write_temp_workspace();
        let report = deps_report(&dir, None).unwrap();
        assert_eq!(report.crates, vec![String::from("core")]);
        assert!(report.external_crates >= 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsafe_collects_missing_safety() {
        let dir = write_temp_workspace();
        let rows = collect_unsafe(&dir);
        assert!(rows.iter().any(|r| r.kind == "unsafe_fn" && !r.safety_comment));
        assert!(rows.iter().any(|r| r.kind == "unsafe_fn" && r.safety_comment));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_shapes_are_compact() {
        let row = SymbolRow {
            crate_name: String::from("c"),
            name: String::from("f"),
            kind: SymbolKind::Fn,
            file: String::from("a.rs"),
            line: 1,
            vis: String::from("pub"),
            sig: String::from("fn f()"),
        };
        let json = symbol_json(&row).to_compact();
        assert!(json.contains("\"schema\"") || json.contains("\"kind\":\"fn\""));
    }
}
