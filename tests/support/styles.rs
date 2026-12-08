use rust_formatter::{
    ArrayStyle, InlineTableStyle, PackageOrder, Spacing, TomlIndent, TomlStyle, TomlVersion,
    TrailingComma, settings,
};

use super::{comments, presets::TOML_PRESETS, spellings, toml_tree::Tree};

pub struct Profile {
    pub name: String,
    pub style: TomlStyle,
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl Profile {
    pub fn reorders_arrays(&self) -> bool {
        self.style.sort_arrays || self.style.sort_targets
    }

    pub fn reorders(&self) -> bool {
        self.style.sorts() || self.style.inline_tables == InlineTableStyle::Section
    }

    pub fn normalize(&self, tree: &Tree) -> Tree {
        tree.normalized(self.reorders_arrays(), self.reorders())
    }

    pub fn comment_view(&self, src: &str) -> Vec<String> {
        let mut list = comments::normalized(src);

        if self.reorders() {
            list.sort();
        }
        list
    }

    pub fn spelling_view(&self, pairs: &[(String, String)]) -> Vec<String> {
        if self.reorders() || self.reorders_arrays() {
            spellings::multiset(pairs)
        } else {
            pairs
                .iter()
                .map(|(path, repr)| format!("{path} = {repr}"))
                .collect()
        }
    }
}

pub fn profiles() -> Vec<Profile> {
    TOML_PRESETS
        .iter()
        .map(|name| Profile {
            name: (*name).to_owned(),
            style: settings::builtin_preset(name)
                .unwrap_or_else(|| panic!("no built-in preset `{name}`"))
                .toml_style(),
        })
        .collect()
}

const STYLE_BYTES: usize = 6;
const MAX_SPACES: u8 = 16;
const MAX_TAB_WIDTH: u8 = 8;
const TAB_INDENT: u8 = 0x80;

pub fn select(data: &[u8]) -> Option<(Profile, &[u8])> {
    let (&selector, rest) = data.split_first()?;
    let mut presets = profiles();

    let index = usize::from(selector) % (presets.len() + 1);

    if index < presets.len() {
        return Some((presets.swap_remove(index), rest));
    }
    decode(rest)
}

pub fn decode(data: &[u8]) -> Option<(Profile, &[u8])> {
    let (fields, rest) = data.split_at_checked(STYLE_BYTES)?;
    let [indent, width, shape, layout, low, high] = <[u8; STYLE_BYTES]>::try_from(fields).ok()?;

    let flags = u16::from_le_bytes([low, high]);
    let bit = |index: u32| flags & (1 << index) != 0;

    let toml_version = pick(shape / 48, [TomlVersion::V1_1, TomlVersion::V1_0]);
    let inline_tables = match pick(
        shape / 3,
        [
            InlineTableStyle::Auto,
            InlineTableStyle::Compact,
            InlineTableStyle::Expand,
            InlineTableStyle::Section,
        ],
    ) {
        InlineTableStyle::Expand if toml_version == TomlVersion::V1_0 => InlineTableStyle::Auto,
        chosen => chosen,
    };
    let max_blank_lines = usize::from((layout >> 4) % 4);

    let style = TomlStyle {
        indent: decode_indent(indent),
        max_width: usize::from(width),
        arrays: pick(
            shape,
            [ArrayStyle::Preserve, ArrayStyle::Auto, ArrayStyle::Expand],
        ),
        inline_tables,
        toml_version,
        trailing_comma: pick(shape / 12, [TrailingComma::Never, TrailingComma::Multiline]),
        directives: layout & 0b100 != 0,
        blank_line_before_tables: layout & 0b1000 != 0,
        max_blank_lines,
        array_spacing: pick(layout, [Spacing::Compact, Spacing::Spaced]),
        inline_table_spacing: pick(layout >> 1, [Spacing::Compact, Spacing::Spaced]),
        align_entries: bit(0),
        align_comments: bit(1),
        indent_tables: bit(2),
        indent_entries: bit(3),
        normalize_keys: bit(4),
        sort_deps: bit(5),
        sort_package: bit(6),
        sort_dep_fields: bit(7),
        sort_features: bit(8),
        sort_arrays: bit(9),
        sort_targets: bit(10),
        sort_tables: bit(11),
        sort_keys: bit(12),
        sort_grouped: bit(13) && max_blank_lines > 0,
        package_order: pick(shape / 24, [PackageOrder::Book, PackageOrder::StyleGuide]),
        cargo_conventions: false,
    };
    let profile = Profile {
        name: format!("{style:?}"),
        style,
    };
    Some((profile, rest))
}

fn decode_indent(byte: u8) -> TomlIndent {
    let tab_width = usize::from(1 + (byte >> 4) % MAX_TAB_WIDTH);

    if byte & TAB_INDENT != 0 {
        TomlIndent::with_tab_width("\t", tab_width)
    } else {
        let spaces = usize::from((byte & 0x7f) % (MAX_SPACES + 1));
        TomlIndent::with_tab_width(&" ".repeat(spaces), tab_width)
    }
}

fn pick<T: Copy, const N: usize>(byte: u8, choices: [T; N]) -> T {
    choices[usize::from(byte) % N]
}
