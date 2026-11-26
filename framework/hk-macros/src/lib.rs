//! Marker attributes of human-kernel.
//!
//! Each attribute returns the item unchanged, so the reviewer sees all the code there
//! is (D37). What they mean is checked by `hk-check`, not here.

#![forbid(unsafe_code)]

use proc_macro::TokenStream;

/// Names the business rules an item implements: `#[rule("R-ORD-2")]`, or a mark of
/// the model for a gap in the requirements: `#[rule("PROPOSED-2")]` (D39).
#[proc_macro_attribute]
pub fn rule(_ids: TokenStream, item: TokenStream) -> TokenStream {
    item
}

/// Marks a guard: a named predicate that a decision may call in a match guard.
#[proc_macro_attribute]
pub fn guard(_args: TokenStream, item: TokenStream) -> TokenStream {
    item
}
