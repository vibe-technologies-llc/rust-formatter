#![allow(dead_code, unused_imports, unused_macros)]

pub mod comments;
pub mod corpus;
pub mod directives;
pub mod generator;
pub mod golden;
pub mod isolation;
pub mod presets;
pub mod rust_comments;
pub mod rust_generator;
pub mod rust_pass_oracle;
pub mod snippets;
pub mod spellings;
pub mod styles;
pub mod toml_tree;
pub mod toolchain;

pub use comments::comments;
pub use directives::{regions, regions_survive, regroup_moves_a_region};
pub use generator::arb_style;
use proptest::test_runner::Config as ProptestConfig;
pub use spellings::{parse_spellings, spellings};
pub use styles::{Profile, profiles};
pub use toml_tree::{Tree, parse_tree, tree_of};
pub(crate) use toolchain::{needs_nightly, needs_stable};
pub use toolchain::{nightly_available, stable_available};

const DEFAULT_CASES: u32 = 256;
const MAX_SHRINK_ITERS: u32 = 8192;

pub fn round_trip(src: &str) -> Result<String, toml_edit::TomlError> {
    Ok(src.parse::<toml_edit::DocumentMut>()?.to_string())
}

pub fn proptest_config() -> ProptestConfig {
    let cases = std::env::var("RUST_FORMATTER_PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_CASES);
    ProptestConfig {
        cases,
        max_shrink_iters: MAX_SHRINK_ITERS,
        ..ProptestConfig::default()
    }
}
