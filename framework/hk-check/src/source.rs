//! Loading a workspace: its crates, which of them are kernels, and their modules.
//!
//! Modules follow `mod` declarations from the crate root, as the compiler does, so a
//! file that no module declares is not read. Code under `#[cfg(test)]` (or a `cfg` that
//! names the `testing` feature) goes into separate modules marked `test`: most checks
//! skip them, a few apply to tests too.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use syn::{Attribute, ImplItem, Item};

use crate::syntax::is_test_cfg;

/// Package names of the framework itself: neither a kernel nor a shell.
const FRAMEWORK: [&str; 5] = ["hk-core", "hk-query", "hk-macros", "hk-driver", "hk-check"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Kernel,
    Shell,
}

pub struct SourceFile {
    pub path: PathBuf,
    pub text: String,
    /// Line ranges (1-based, inclusive) of code under a test `cfg`.
    pub test_lines: Vec<(usize, usize)>,
    /// The whole file is test code.
    pub test: bool,
}

impl SourceFile {
    pub fn is_test_line(&self, line: usize) -> bool {
        self.test || self.test_lines.iter().any(|&(from, to)| (from..=to).contains(&line))
    }
}

pub struct Module {
    /// `["crate", "orders", "machine"]`.
    pub path: Vec<String>,
    pub file: usize,
    pub items: Vec<Item>,
    /// Attributes of the module: on its `mod` declaration and inside its file or block.
    pub attrs: Vec<Attribute>,
    pub test: bool,
}

pub struct Crate {
    pub package: String,
    /// The name other crates use for it in paths.
    pub lib: String,
    pub dir: PathBuf,
    pub manifest_path: PathBuf,
    pub manifest_text: String,
    pub manifest: toml::Table,
    pub role: Role,
    pub files: Vec<SourceFile>,
    pub modules: Vec<Module>,
    /// Inner attributes of the crate root: `#![no_std]` and the lints.
    pub root_attrs: Vec<Attribute>,
}

impl Crate {
    pub fn module_file(&self, module: usize) -> &SourceFile {
        &self.files[self.modules[module].file]
    }
}

#[derive(Debug)]
pub struct LoadError(pub String);

/// The crate directories of the workspace at `root`, or `root` itself if it is a
/// single package. A directory without a manifest stands for the crates directly
/// inside it, such as a kernel and its shell that belong to a larger workspace.
pub fn members(root: &Path) -> Result<Vec<PathBuf>, LoadError> {
    if !root.join("Cargo.toml").is_file() {
        let mut found: Vec<PathBuf> = fs::read_dir(root)
            .map_err(|e| LoadError(format!("cannot read {}: {e}", root.display())))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|dir| dir.join("Cargo.toml").is_file())
            .collect();
        found.sort();
        if found.is_empty() {
            return Err(LoadError(format!("no Cargo.toml in {} or the directories inside it", root.display())));
        }
        return Ok(found);
    }
    let manifest = read_manifest(&root.join("Cargo.toml"))?.1;
    let Some(workspace) = manifest.get("workspace").and_then(|w| w.as_table()) else {
        return Ok(vec![root.to_path_buf()]);
    };
    let mut dirs = Vec::new();
    let listed = workspace.get("members").and_then(|m| m.as_array()).cloned().unwrap_or_default();
    for member in listed.iter().filter_map(|m| m.as_str()) {
        match member.strip_suffix("/*") {
            Some(parent) => {
                let mut found: Vec<PathBuf> = fs::read_dir(root.join(parent))
                    .map_err(|e| LoadError(format!("cannot read {parent}: {e}")))?
                    .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                    .filter(|dir| dir.join("Cargo.toml").is_file())
                    .collect();
                found.sort();
                dirs.extend(found);
            }
            None => dirs.push(root.join(member)),
        }
    }
    if manifest.get("package").is_some() {
        dirs.insert(0, root.to_path_buf());
    }
    Ok(dirs)
}

/// Loads one crate, or nothing if it is part of the framework.
pub fn load_crate(dir: &Path) -> Result<Option<Crate>, LoadError> {
    let manifest_path = dir.join("Cargo.toml");
    let (manifest_text, manifest) = read_manifest(&manifest_path)?;
    let Some(package) = manifest.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()) else {
        return Ok(None);
    };
    let package = package.to_string();
    if FRAMEWORK.contains(&package.as_str()) {
        return Ok(None);
    }
    let role = if is_kernel(&manifest) { Role::Kernel } else { Role::Shell };
    let lib_table = manifest.get("lib").and_then(|l| l.as_table());
    let lib = lib_table
        .and_then(|l| l.get("name"))
        .and_then(|n| n.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| package.replace('-', "_"));
    let root_file = match lib_table.and_then(|l| l.get("path")).and_then(|p| p.as_str()) {
        Some(path) => dir.join(path),
        None if dir.join("src/lib.rs").is_file() => dir.join("src/lib.rs"),
        None => dir.join("src/main.rs"),
    };
    let mut loader = Loader { files: Vec::new(), modules: Vec::new() };
    let root = loader.load_file(&root_file, vec!["crate".into()], Vec::new(), false)?;
    let root_attrs = root.map(|file| file.attrs).unwrap_or_default();
    // Integration tests and benches of the crate: separate crates, all test code.
    for sub in ["tests", "benches"] {
        let Ok(entries) = fs::read_dir(dir.join(sub)) else { continue };
        let mut roots: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
            .collect();
        roots.sort();
        for path in roots {
            loader.load_file(&path, vec!["crate".into()], Vec::new(), true)?;
        }
    }
    Ok(Some(Crate {
        package,
        lib,
        dir: dir.to_path_buf(),
        manifest_path,
        manifest_text,
        manifest,
        role,
        files: loader.files,
        modules: loader.modules,
        root_attrs,
    }))
}

/// A kernel uses `hk-core` under the name `hk`.
fn is_kernel(manifest: &toml::Table) -> bool {
    let dependency = manifest.get("dependencies").and_then(|d| d.get("hk"));
    dependency.and_then(|d| d.get("package")).and_then(|p| p.as_str()) == Some("hk-core")
}

fn read_manifest(path: &Path) -> Result<(String, toml::Table), LoadError> {
    let text = fs::read_to_string(path).map_err(|e| LoadError(format!("cannot read {}: {e}", path.display())))?;
    let table = text.parse::<toml::Table>().map_err(|e| LoadError(format!("cannot parse {}: {e}", path.display())))?;
    Ok((text, table))
}

struct Loader {
    files: Vec<SourceFile>,
    modules: Vec<Module>,
}

impl Loader {
    /// Reads a file as the module `path` and the modules it declares.
    fn load_file(
        &mut self,
        file: &Path,
        path: Vec<String>,
        mut attrs: Vec<Attribute>,
        test: bool,
    ) -> Result<Option<syn::File>, LoadError> {
        let Ok(text) = fs::read_to_string(file) else { return Ok(None) };
        let parsed = syn::parse_file(&text).map_err(|e| LoadError(format!("cannot parse {}: {e}", file.display())))?;
        let index = self.files.len();
        self.files.push(SourceFile { path: file.to_path_buf(), text, test_lines: Vec::new(), test });
        let children = child_dir(file);
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        attrs.extend(parsed.attrs.iter().cloned());
        let module = Module { path, file: index, items: parsed.items.clone(), attrs, test };
        self.add_module(module, &dir, &children)?;
        Ok(Some(parsed))
    }

    /// Adds `module` with its items split: test code goes into a module of its own, and
    /// declared modules are loaded in turn. `dir` is where `#[path]` starts, `children`
    /// where the files of declared modules live.
    fn add_module(&mut self, module: Module, dir: &Path, children: &Path) -> Result<(), LoadError> {
        let Module { path, file, items, attrs, test } = module;
        let mut kept = Vec::new();
        let mut tests = Vec::new();
        for item in items {
            let item_test = test || item_attrs(&item).is_some_and(|attrs| attrs.iter().any(is_test_cfg));
            if item_test && !test {
                self.mark_test_lines(file, &item);
            }
            match item {
                Item::Mod(module) => {
                    let mut child = path.clone();
                    child.push(module.ident.to_string());
                    match module.content {
                        Some((_, inner)) => {
                            let nested = children.join(module.ident.to_string());
                            let inline =
                                Module { path: child, file, items: inner, attrs: module.attrs, test: item_test };
                            self.add_module(inline, children, &nested)?;
                        }
                        None => {
                            let target = match path_attr(&module.attrs) {
                                Some(explicit) => dir.join(explicit),
                                None => {
                                    let name = module.ident.to_string();
                                    let flat = children.join(format!("{name}.rs"));
                                    if flat.is_file() { flat } else { children.join(name).join("mod.rs") }
                                }
                            };
                            self.load_file(&target, child, module.attrs, item_test)?;
                        }
                    }
                }
                Item::Impl(mut block) if !item_test => {
                    // Test-only methods of an impl block go with the test code.
                    let (test_items, items): (Vec<ImplItem>, Vec<ImplItem>) =
                        block.items.into_iter().partition(|inner| impl_item_attrs(inner).iter().any(is_test_cfg));
                    for inner in &test_items {
                        let span = syn::spanned::Spanned::span(inner);
                        self.files[file].test_lines.push((span.start().line, span.end().line));
                    }
                    block.items = items;
                    kept.push(Item::Impl(block));
                }
                other if item_test && !test => tests.push(other),
                other => kept.push(other),
            }
        }
        if !tests.is_empty() {
            self.modules.push(Module { path: path.clone(), file, items: tests, attrs: Vec::new(), test: true });
        }
        self.modules.push(Module { path, file, items: kept, attrs, test });
        Ok(())
    }

    fn mark_test_lines(&mut self, file: usize, item: &Item) {
        let span = syn::spanned::Spanned::span(item);
        self.files[file].test_lines.push((span.start().line, span.end().line));
    }
}

/// Where the files of modules declared in `file` live.
fn child_dir(file: &Path) -> PathBuf {
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    match stem {
        "lib" | "main" | "mod" => dir,
        _ if file.parent().and_then(|p| p.file_name()).is_some_and(|n| n == "tests" || n == "benches") => dir,
        _ => dir.join(stem),
    }
}

fn path_attr(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find(|attr| attr.path().is_ident("path")).and_then(|attr| match &attr.meta {
        syn::Meta::NameValue(pair) => match &pair.value {
            syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(lit), .. }) => Some(lit.value()),
            _ => None,
        },
        _ => None,
    })
}

pub fn item_attrs(item: &Item) -> Option<&[Attribute]> {
    Some(match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => return None,
    })
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(i) => &i.attrs,
        ImplItem::Fn(i) => &i.attrs,
        ImplItem::Type(i) => &i.attrs,
        ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

/// The set of files of a crate that hold any non-test code, for scanning comments.
pub fn code_files(krate: &Crate) -> BTreeSet<usize> {
    krate.modules.iter().filter(|m| !m.test).map(|m| m.file).collect()
}
