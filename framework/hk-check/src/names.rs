//! Names in one module: what `use` brings in and what the module declares. Without
//! types this is the only way to tell a kernel type from a type of the same name
//! elsewhere.

use std::collections::{HashMap, HashSet};

use syn::{Item, UseTree};

use crate::source::Module;

pub struct Scope {
    module: Vec<String>,
    imports: HashMap<String, Vec<String>>,
    /// `use path::*`: the paths, with their place in the file.
    pub globs: Vec<(Vec<String>, (usize, usize))>,
    local: HashSet<String>,
}

impl Scope {
    pub fn of(module: &Module) -> Scope {
        let mut scope =
            Scope { module: module.path.clone(), imports: HashMap::new(), globs: Vec::new(), local: HashSet::new() };
        for item in &module.items {
            match item {
                Item::Use(used) => scope.add_use(Vec::new(), &used.tree),
                Item::Struct(i) => _ = scope.local.insert(i.ident.to_string()),
                Item::Enum(i) => _ = scope.local.insert(i.ident.to_string()),
                Item::Type(i) => _ = scope.local.insert(i.ident.to_string()),
                Item::Union(i) => _ = scope.local.insert(i.ident.to_string()),
                Item::Fn(i) => _ = scope.local.insert(i.sig.ident.to_string()),
                Item::Const(i) => _ = scope.local.insert(i.ident.to_string()),
                Item::Trait(i) => _ = scope.local.insert(i.ident.to_string()),
                _ => {}
            }
        }
        scope
    }

    fn add_use(&mut self, prefix: Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                let mut next = prefix;
                next.push(path.ident.to_string());
                self.add_use(next, &path.tree);
            }
            UseTree::Name(name) => {
                let ident = name.ident.to_string();
                if ident == "self" {
                    if let Some(last) = prefix.last().cloned() {
                        let full = self.absolute(&prefix);
                        self.imports.insert(last, full);
                    }
                } else {
                    let mut full = prefix;
                    full.push(ident.clone());
                    let full = self.absolute(&full);
                    self.imports.insert(ident, full);
                }
            }
            UseTree::Rename(rename) => {
                let mut full = prefix;
                full.push(rename.ident.to_string());
                let full = self.absolute(&full);
                self.imports.insert(rename.rename.to_string(), full);
            }
            UseTree::Glob(glob) => {
                let full = self.absolute(&prefix);
                self.globs.push((full, crate::syntax::place_of(glob)));
            }
            UseTree::Group(group) => {
                for tree in &group.items {
                    self.add_use(prefix.clone(), tree);
                }
            }
        }
    }

    /// `self::x` and `super::x` become paths from `crate`.
    fn absolute(&self, path: &[String]) -> Vec<String> {
        let Some(first) = path.first() else { return Vec::new() };
        match first.as_str() {
            "self" => self.module.iter().chain(&path[1..]).cloned().collect(),
            "super" => {
                let mut base = self.module.clone();
                let mut rest = path;
                while rest.first().map(String::as_str) == Some("super") {
                    base.pop();
                    rest = &rest[1..];
                }
                base.into_iter().chain(rest.iter().cloned()).collect()
            }
            _ => path.to_vec(),
        }
    }

    /// The full path a path in this module stands for. A path that starts with a name
    /// the module neither declares nor imports stays as written.
    pub fn resolve(&self, path: &[String]) -> Vec<String> {
        let Some(first) = path.first() else { return Vec::new() };
        match first.as_str() {
            "crate" => path.to_vec(),
            "self" | "super" => self.absolute(path),
            _ if self.local.contains(first) => self.module.iter().chain(path).cloned().collect(),
            _ => match self.imports.get(first) {
                Some(full) => full.iter().chain(&path[1..]).cloned().collect(),
                None => path.to_vec(),
            },
        }
    }

    pub fn resolve_path(&self, path: &syn::Path) -> Vec<String> {
        self.resolve(&crate::syntax::segments(path))
    }

    /// Whether the name was brought in by `use`.
    pub fn imported(&self, name: &str) -> Option<&Vec<String>> {
        self.imports.get(name)
    }
}
