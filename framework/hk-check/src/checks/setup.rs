//! B6. How a kernel crate is set up (ARCHITECTURE.md, section 3.1; D61).

use syn::visit::Visit;

use super::{Sink, manifest_place};
use crate::kernel::{KernelIndex, Kind};
use crate::source::Crate;
use crate::syntax::{cfg_attr_parts, compact, derives, last_ident, place_of};

/// Lints every kernel denies at its root (D27).
const LINTS: [&str; 7] = [
    "clippy::unwrap_used",
    "clippy::expect_used",
    "clippy::panic",
    "clippy::indexing_slicing",
    "clippy::arithmetic_side_effects",
    "clippy::as_conversions",
    "clippy::float_arithmetic",
];
/// Dependencies a kernel may have; `serde` without its default features.
const DEPENDENCIES: [&str; 4] = ["hk", "hk-query", "hk-macros", "serde"];
const DERIVES: [&str; 4] = ["Clone", "Copy", "Serialize", "Deserialize"];
const IDENTITY_DERIVES: [&str; 6] = ["PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Debug"];
const TEST_DERIVES: [&str; 2] = ["PartialEq", "Debug"];

pub fn check(krate: &Crate, index: &KernelIndex, sink: &mut Sink) {
    root_attributes(krate, sink);
    no_allow(krate, sink);
    manifest(krate, sink);
    allowed_derives(index, sink);
}

fn root_attributes(krate: &Crate, sink: &mut Sink) {
    let Some(root) = krate.modules.iter().position(|m| m.path == ["crate"] && !m.test) else { return };
    let root_file = sink.file_of(root);
    let inner: Vec<String> = krate.root_attrs.iter().map(|a| compact(&a.meta)).collect();
    let missing = |wanted: &str| !inner.iter().any(|attr| attr == wanted);
    let mut absent = Vec::new();
    if missing("no_std") {
        absent.push("`#![no_std]`".to_string());
    }
    if missing("forbid(unsafe_code)") {
        absent.push("`#![forbid(unsafe_code)]`".to_string());
    }
    let denied: String = inner.iter().filter(|a| a.starts_with("deny(")).cloned().collect();
    for lint in LINTS {
        if !denied.contains(lint) {
            absent.push(format!("`#![deny({lint})]`"));
        }
    }
    if !absent.is_empty() {
        sink.push(
            "B6",
            &root_file,
            (1, 1),
            format!("the kernel root lacks {}", absent.join(", ")),
            "a kernel is `no_std`, forbids `unsafe` and denies the lints that can panic or lose precision; put them at the top of the crate root",
        );
    }
}

/// No `#[allow]`, `#[expect]` or `cfg_attr(.., allow(..))` anywhere in kernel code.
fn no_allow(krate: &Crate, sink: &mut Sink) {
    for (module, items) in sink.kernel_code() {
        let file = sink.file_of(module);
        let mut finder = Allows(Vec::new());
        for attr in &krate.modules[module].attrs {
            finder.visit_attribute(attr);
        }
        for item in items {
            finder.visit_item(item);
        }
        for place in finder.0 {
            sink.push(
                "B6",
                &file,
                place,
                "a lint is allowed in a kernel".into(),
                "the lints of a kernel are not switched off; rewrite the code so the lint passes, or write the blocker into QUESTIONS.md",
            );
        }
    }
}

struct Allows(Vec<(usize, usize)>);

impl<'a> Visit<'a> for Allows {
    fn visit_attribute(&mut self, attr: &'a syn::Attribute) {
        let name = last_ident(attr.path()).unwrap_or_default();
        let allows = match name.as_str() {
            "allow" | "expect" => true,
            "cfg_attr" => cfg_attr_parts(attr).is_some_and(|(_, inner)| {
                inner.iter().any(|m| matches!(last_ident(m.path()).as_deref(), Some("allow" | "expect")))
            }),
            _ => false,
        };
        if allows {
            self.0.push(place_of(attr));
        }
    }
}

fn manifest(krate: &Crate, sink: &mut Sink) {
    let path = krate.manifest_path.clone();
    if krate.dir.join("build.rs").is_file() || krate.manifest.get("package").and_then(|p| p.get("build")).is_some() {
        sink.push(
            "B6",
            &path,
            manifest_place(&krate.manifest_text, "build"),
            "a kernel has a build script".into(),
            "a kernel has no `build.rs`: generated code is code nobody reads",
        );
    }
    for section in ["dependencies", "build-dependencies"] {
        let Some(table) = krate.manifest.get(section).and_then(|d| d.as_table()) else { continue };
        for (name, spec) in table {
            if !DEPENDENCIES.contains(&name.as_str()) {
                sink.push(
                    "B6",
                    &path,
                    manifest_place(&krate.manifest_text, name),
                    format!("the kernel depends on `{name}`"),
                    "a kernel depends only on the framework (`hk`, `hk-query`, `hk-macros`) and `serde` without default features; I/O and other libraries belong to the shell",
                );
            } else if name == "serde" && spec.get("default-features").and_then(|d| d.as_bool()) != Some(false) {
                sink.push(
                    "B6",
                    &path,
                    manifest_place(&krate.manifest_text, name),
                    "the kernel uses `serde` with its default features".into(),
                    "write `serde = { version = \"1\", default-features = false, features = [\"alloc\", \"derive\"] }`",
                );
            }
        }
    }
}

fn allowed_derives(index: &KernelIndex, sink: &mut Sink) {
    for (ty, def) in index.types.iter().enumerate() {
        let identity = index.has(ty, Kind::Identity);
        let file = sink.file_of(def.module);
        for derived in derives(def.attrs()) {
            let name = derived.name.as_str();
            let allowed = DERIVES.contains(&name)
                || (identity && IDENTITY_DERIVES.contains(&name))
                || (derived.test_only && TEST_DERIVES.contains(&name));
            if allowed {
                continue;
            }
            let help = if TEST_DERIVES.contains(&name) {
                "observing traits on domain types exist only for scenarios: derive them under `#[cfg_attr(any(test, feature = \"testing\"), derive(..))]`"
            } else {
                "a kernel type derives only `Clone`, `Copy`, `Serialize` and `Deserialize`; identity types may also compare, hash and `Debug`"
            };
            sink.push("B6", &file, derived.place, format!("`{}` derives `{name}`", def.name), help);
        }
    }
}
