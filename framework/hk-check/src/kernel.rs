//! What the checks need to know about a kernel: its types and their kinds, its
//! machines, guards and constructors. Kinds come from syntax only (D61, item 1).

use std::collections::{BTreeSet, HashMap, HashSet};

use syn::{Fields, ImplItem, Item, ItemImpl, Type, Visibility};

use crate::names::Scope;
use crate::source::Crate;
use crate::syntax::{builds, has_attr, has_receiver, last_ident, return_type, type_paths};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Value,
    Witness,
    Obligation,
    Identity,
    Machine,
    /// Event, change, command, timer or rejection of a machine.
    Vocabulary,
    State,
    Row,
    /// An empty enum: the kind of an entity (`Key<Customer>`).
    EntityKind,
    /// Data of a command, or a part of it its public methods hand out.
    Payload,
    DecoderError,
    /// A contract, or a part of it reachable through its public fields.
    Contract,
}

pub struct TypeDef {
    pub name: String,
    pub path: Vec<String>,
    pub module: usize,
    pub public: bool,
    pub item: Item,
    pub place: (usize, usize),
}

impl TypeDef {
    pub fn attrs(&self) -> &[syn::Attribute] {
        crate::source::item_attrs(&self.item).unwrap_or_default()
    }

    /// Fields of a struct, or of every variant of an enum.
    pub fn fields(&self) -> Vec<&syn::Field> {
        match &self.item {
            Item::Struct(s) => s.fields.iter().collect(),
            Item::Enum(e) => e.variants.iter().flat_map(|v| v.fields.iter()).collect(),
            _ => Vec::new(),
        }
    }
}

/// An `impl` block of the kernel, with its type resolved.
pub struct ImplBlock {
    pub module: usize,
    pub trait_name: Option<String>,
    pub self_type: Option<usize>,
    pub item: ItemImpl,
}

/// Where an obligation sits in a variant or a struct.
pub struct ObligationSlot {
    /// The enum, for a variant.
    pub owner: Option<String>,
    pub count: usize,
    pub field: Slot,
}

pub enum Slot {
    Index(usize),
    Name(String),
}

pub struct KernelIndex {
    pub lib: String,
    pub scopes: Vec<Scope>,
    pub types: Vec<TypeDef>,
    by_path: HashMap<Vec<String>, usize>,
    by_name: HashMap<String, Vec<usize>>,
    pub kinds: Vec<BTreeSet<Kind>>,
    pub impls: Vec<ImplBlock>,
    /// Names of functions marked `#[guard]`.
    pub guards: HashSet<String>,
    /// Variant or struct name → where an obligation sits in it.
    pub obligation_slots: HashMap<String, Vec<ObligationSlot>>,
    /// The event type of a machine → the machine.
    pub events: HashMap<usize, usize>,
}

impl KernelIndex {
    pub fn build(krate: &Crate) -> KernelIndex {
        let scopes: Vec<Scope> = krate.modules.iter().map(Scope::of).collect();
        let mut index = KernelIndex {
            lib: krate.lib.clone(),
            scopes,
            types: Vec::new(),
            by_path: HashMap::new(),
            by_name: HashMap::new(),
            kinds: Vec::new(),
            impls: Vec::new(),
            guards: HashSet::new(),
            obligation_slots: HashMap::new(),
            events: HashMap::new(),
        };
        for (module_index, module) in krate.modules.iter().enumerate().filter(|(_, m)| !m.test) {
            for item in &module.items {
                index.add_item(module_index, &module.path, item);
            }
        }
        index.kinds = vec![BTreeSet::new(); index.types.len()];
        for (module_index, module) in krate.modules.iter().enumerate().filter(|(_, m)| !m.test) {
            for item in &module.items {
                if let Item::Impl(block) = item {
                    let self_type = index.type_of(module_index, &block.self_ty);
                    let trait_name = block.trait_.as_ref().and_then(|(path, _)| last_ident(path));
                    index.impls.push(ImplBlock { module: module_index, trait_name, self_type, item: block.clone() });
                }
            }
        }
        index.classify();
        index.find_obligation_slots();
        index
    }

    fn add_item(&mut self, module: usize, module_path: &[String], item: &Item) {
        let (ident, vis) = match item {
            Item::Struct(i) => (&i.ident, &i.vis),
            Item::Enum(i) => (&i.ident, &i.vis),
            Item::Type(i) => (&i.ident, &i.vis),
            Item::Union(i) => (&i.ident, &i.vis),
            Item::Fn(f) => {
                if has_attr(&f.attrs, "guard") {
                    self.guards.insert(f.sig.ident.to_string());
                }
                return;
            }
            _ => return,
        };
        let name = ident.to_string();
        let mut path = module_path.to_vec();
        path.push(name.clone());
        let index = self.types.len();
        self.by_path.insert(path.clone(), index);
        self.by_name.entry(name.clone()).or_default().push(index);
        self.types.push(TypeDef {
            name,
            path,
            module,
            public: matches!(vis, Visibility::Public(_)),
            item: item.clone(),
            place: crate::syntax::place_of(ident),
        });
    }

    /// The kernel type a path in `module` names, if any.
    pub fn lookup(&self, module: usize, path: &syn::Path) -> Option<usize> {
        self.lookup_resolved(&self.scopes[module].resolve_path(path))
    }

    /// A full path from `crate`, or a bare name brought in by a glob import.
    pub fn lookup_resolved(&self, path: &[String]) -> Option<usize> {
        if let Some(&found) = self.by_path.get(path) {
            return Some(found);
        }
        if path.len() == 1 || path.first().map(String::as_str) == Some("crate") {
            return self.unique_name(path.last()?);
        }
        None
    }

    /// A type by its name, if only one type of the kernel has it.
    pub fn unique_name(&self, name: &str) -> Option<usize> {
        match self.by_name.get(name).map(Vec::as_slice) {
            Some([only]) => Some(*only),
            _ => None,
        }
    }

    /// The kernel type of an `impl` block's `Self`, or of any type with a path.
    fn type_of(&self, module: usize, ty: &Type) -> Option<usize> {
        match ty {
            Type::Path(path) => self.lookup(module, &path.path),
            _ => None,
        }
    }

    /// Kernel types named anywhere inside `ty`.
    pub fn types_in(&self, module: usize, ty: &Type, self_type: Option<usize>) -> Vec<usize> {
        type_paths(ty)
            .into_iter()
            .filter_map(|path| if path.is_ident("Self") { self_type } else { self.lookup(module, path) })
            .collect()
    }

    pub fn has(&self, ty: usize, kind: Kind) -> bool {
        self.kinds[ty].contains(&kind)
    }

    pub fn is_domain(&self, ty: usize) -> bool {
        self.has(ty, Kind::Value) || self.has(ty, Kind::Witness)
    }

    fn classify(&mut self) {
        let mut marks: Vec<(usize, Kind)> = Vec::new();
        let mut events: Vec<(usize, usize)> = Vec::new();
        for (index, def) in self.types.iter().enumerate() {
            if let Item::Enum(e) = &def.item
                && e.variants.is_empty()
            {
                marks.push((index, Kind::EntityKind));
            }
        }
        for block in &self.impls {
            let Some(ty) = block.self_type else { continue };
            let kind = match block.trait_name.as_deref() {
                Some("Value") => Kind::Value,
                Some("Witness") => Kind::Witness,
                Some("Obligation") => {
                    marks.push((ty, Kind::Witness));
                    Kind::Obligation
                }
                Some("Identity") => Kind::Identity,
                Some("Payload") => Kind::Payload,
                Some("Contract") => Kind::Contract,
                Some("Machine") => {
                    for inner in &block.item.items {
                        if let ImplItem::Type(assoc) = inner
                            && ["Event", "Change", "Command", "Timer", "Rejection"]
                                .contains(&assoc.ident.to_string().as_str())
                        {
                            for found in self.types_in(block.module, &assoc.ty, Some(ty)) {
                                marks.push((found, Kind::Vocabulary));
                                if assoc.ident == "Event" {
                                    events.push((found, ty));
                                }
                            }
                        }
                    }
                    for field in self.types[ty].fields() {
                        for found in self.types_in(self.types[ty].module, &field.ty, Some(ty)) {
                            marks.push((found, Kind::State));
                        }
                    }
                    Kind::Machine
                }
                Some("Indexed") => {
                    for inner in &block.item.items {
                        if let ImplItem::Type(assoc) = inner
                            && assoc.ident == "Row"
                        {
                            for found in self.types_in(block.module, &assoc.ty, Some(ty)) {
                                marks.push((found, Kind::Row));
                            }
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            marks.push((ty, kind));
        }
        for (ty, kind) in marks {
            self.kinds[ty].insert(kind);
        }
        self.events.extend(events);
        // Errors of decoders: `E` in `Result<Self, E>` of a public constructor.
        let mut errors = Vec::new();
        for block in self.inherent() {
            let Some(ty) = block.self_type else { continue };
            if !self.is_domain(ty) {
                continue;
            }
            for method in methods(&block.item) {
                if !matches!(method.vis, Visibility::Public(_)) || has_receiver(&method.sig) {
                    continue;
                }
                let Some(Some(error)) = return_type(&method.sig).and_then(|r| builds(r, &self.types[ty].name)) else {
                    continue;
                };
                errors.extend(self.types_in(block.module, error, Some(ty)));
            }
        }
        for error in errors {
            self.kinds[error].insert(Kind::DecoderError);
        }
        self.close_over_parts();
    }

    /// Parts of command data (what its public methods return) and of contracts (what
    /// their public fields hold) take the kind of the whole.
    fn close_over_parts(&mut self) {
        loop {
            let mut found = Vec::new();
            for block in self.inherent() {
                let Some(ty) = block.self_type else { continue };
                if !self.has(ty, Kind::Payload) {
                    continue;
                }
                for method in methods(&block.item).filter(|m| matches!(m.vis, Visibility::Public(_))) {
                    if let Some(returned) = return_type(&method.sig) {
                        for part in self.types_in(block.module, returned, Some(ty)) {
                            found.push((part, Kind::Payload));
                        }
                    }
                }
            }
            for (ty, def) in self.types.iter().enumerate() {
                if !self.has(ty, Kind::Contract) {
                    continue;
                }
                for field in def.fields().into_iter().filter(|f| matches!(f.vis, Visibility::Public(_))) {
                    for part in self.types_in(def.module, &field.ty, Some(ty)) {
                        found.push((part, Kind::Contract));
                    }
                }
            }
            let mut changed = false;
            for (ty, kind) in found {
                changed |= self.kinds[ty].insert(kind);
            }
            if !changed {
                return;
            }
        }
    }

    pub fn inherent(&self) -> impl Iterator<Item = &ImplBlock> {
        self.impls.iter().filter(|block| block.trait_name.is_none())
    }

    pub fn impls_of(&self, trait_name: &str) -> impl Iterator<Item = &ImplBlock> {
        self.impls.iter().filter(move |block| block.trait_name.as_deref() == Some(trait_name))
    }

    /// Functions of `impl T` without `self` that build `T`.
    pub fn constructors(&self, ty: usize) -> Vec<&syn::ImplItemFn> {
        let name = &self.types[ty].name;
        self.inherent()
            .filter(|block| block.self_type == Some(ty))
            .flat_map(|block| methods(&block.item))
            .filter(|method| !has_receiver(&method.sig))
            .filter(|method| return_type(&method.sig).and_then(|r| builds(r, name)).is_some())
            .collect()
    }

    fn find_obligation_slots(&mut self) {
        let obligations: HashSet<String> = (0..self.types.len())
            .filter(|&t| self.has(t, Kind::Obligation))
            .map(|t| self.types[t].name.clone())
            .collect();
        if obligations.is_empty() {
            return;
        }
        let holds = |ty: &Type| type_paths(ty).iter().any(|p| last_ident(p).is_some_and(|n| obligations.contains(&n)));
        let mut slots: Vec<(String, ObligationSlot)> = Vec::new();
        for def in &self.types {
            let mut add = |name: String, owner: Option<String>, fields: &Fields| {
                for (position, field) in fields.iter().enumerate() {
                    if holds(&field.ty) {
                        let field_slot = match &field.ident {
                            Some(ident) => Slot::Name(ident.to_string()),
                            None => Slot::Index(position),
                        };
                        slots.push((
                            name.clone(),
                            ObligationSlot { owner: owner.clone(), count: fields.len(), field: field_slot },
                        ));
                    }
                }
            };
            match &def.item {
                Item::Struct(s) => add(def.name.clone(), None, &s.fields),
                Item::Enum(e) => {
                    for variant in &e.variants {
                        add(variant.ident.to_string(), Some(def.name.clone()), &variant.fields);
                    }
                }
                _ => {}
            }
        }
        for (name, slot) in slots {
            self.obligation_slots.entry(name).or_default().push(slot);
        }
    }
}

pub fn methods(block: &ItemImpl) -> impl Iterator<Item = &syn::ImplItemFn> {
    block.items.iter().filter_map(|item| match item {
        ImplItem::Fn(method) => Some(method),
        _ => None,
    })
}
