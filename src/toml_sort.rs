use std::{cmp::Ordering, mem};

use toml_edit::{Array, ArrayOfTables, Decor, InlineTable, Item, KeyMut, Table, Value};

use crate::{
    toml_directive::{Guard, GuardMut, Handoff, Step},
    toml_fmt::is_deps_section,
    toml_scan::{array_body_has_comment, inline_body_has_comment, raw_to_str},
    toml_style::{DEP_ORDER, PACKAGE_ORDER, PackageOrder, TABLE_ORDER, TomlStyle},
    version_sort::version_cmp,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Root,
    Workspace,
    Package,
    Features,
    /// `[patch]` itself. Its dependency tables are one level further down, which
    /// is what separates it from every other dependency section.
    Patch,
    Target,
    TargetCfg,
    Deps,
    DepEntry,
    Other,
}

/// How one table's keys are ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Version,
    /// Known names in the listed order, then everything else in the order it was
    /// written.
    Known(&'static [&'static str]),
    /// `name`, `version`, every other key version-sorted, `description` last.
    StyleGuidePackage,
}

impl Rule {
    /// A permutation of `keys`, not a sorted list. Every sort here is stable, so
    /// keys a rule cannot separate keep the arrangement they were written in.
    fn order(self, keys: &[&str]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..keys.len()).collect();

        match self {
            Self::Version => order.sort_by(|&a, &b| version_cmp(keys[a], keys[b])),
            Self::Known(known) => order.sort_by_key(|&index| rank_in(known, keys[index])),
            Self::StyleGuidePackage => order.sort_by(|&a, &b| {
                let (a, b) = (keys[a], keys[b]);
                match (style_guide_rank(a), style_guide_rank(b)) {
                    (rank, other) if rank != other => rank.cmp(&other),
                    (MIDDLE_RANK, _) => version_cmp(a, b),
                    _ => Ordering::Equal,
                }
            }),
        }
        order
    }
}

fn rank_in(known: &[&str], key: &str) -> usize {
    known
        .iter()
        .position(|name| *name == key)
        .unwrap_or(known.len())
}

/// The bucket every key that is neither `name`, `version` nor `description`
/// falls into, and the only one whose members are version-sorted.
const MIDDLE_RANK: usize = 2;

fn style_guide_rank(key: &str) -> usize {
    match key {
        "name" => 0,
        "version" => 1,
        "description" => 3,
        _ => MIDDLE_RANK,
    }
}

pub(crate) fn sort_document(
    root: &mut Table,
    source: &str,
    style: &TomlStyle,
    guard: GuardMut<'_>,
) {
    walk(root, Section::Root, source, style, guard);
}

fn walk(
    table: &mut Table,
    section: Section,
    source: &str,
    style: &TomlStyle,
    mut guard: GuardMut<'_>,
) {
    if let Some(rule) = rule_for(section, style) {
        let handoffs = reorder(table, source, style, rule, guard.guard());

        guard.apply(handoffs);
    }

    for (key, item) in table.iter_mut() {
        let name = key.get();
        match item {
            Item::Value(value) => {
                if !guard.guard().key_frozen(name) {
                    walk_value(value, section, name, source, style, false);
                }
            }

            Item::Table(child) => {
                let child_section = descend(section, name, false);

                walk(child, child_section, source, style, guard.child(name, 0));
            }

            Item::ArrayOfTables(children) => {
                if style.sort_targets
                    && section == Section::Root
                    && is_target_array(name)
                    && !guard.guard().touched(name)
                {
                    sort_target_array(children, source);
                }

                let child_section = descend(section, name, true);

                for (index, child) in children.iter_mut().enumerate() {
                    walk(
                        child,
                        child_section,
                        source,
                        style,
                        guard.child(name, index),
                    );
                }
            }

            Item::None => {}
        }
    }
}

fn walk_value(
    value: &mut Value,
    section: Section,
    name: &str,
    source: &str,
    style: &TomlStyle,
    braces_commented: bool,
) {
    match value {
        Value::InlineTable(table) => {
            let inner = descend(section, name, false);
            let commented = if table.is_dotted() {
                braces_commented
            } else {
                inline_body_has_comment(table, source)
            };

            if let Some(rule) = rule_for(inner, style)
                && !commented
            {
                reorder_inline(table, rule);
            }

            for (key, child) in table.iter_mut() {
                let child_name = key.get().to_owned();

                walk_value(child, inner, &child_name, source, style, commented);
            }
        }

        Value::Array(array) => {
            if style.sort_arrays && sortable_array(section, name) {
                sort_array(array, source);
            }

            for element in array.iter_mut() {
                walk_value(element, Section::Other, "", source, style, false);
            }
        }

        _ => {}
    }
}

fn rule_for(section: Section, style: &TomlStyle) -> Option<Rule> {
    match section {
        Section::Deps if style.sort_deps => Some(Rule::Version),
        Section::Package if style.sort_package => Some(match style.package_order {
            PackageOrder::Book => Rule::Known(PACKAGE_ORDER),
            PackageOrder::StyleGuide => Rule::StyleGuidePackage,
        }),
        Section::DepEntry if style.sort_dep_fields => Some(Rule::Known(DEP_ORDER)),
        Section::Features if style.sort_features => Some(Rule::Version),
        Section::Root if style.sort_tables => Some(Rule::Known(TABLE_ORDER)),
        // `--sort-keys` is the Style Guide's "version-sort key names within each
        // section" rule. `[package]` has its own order, and the document
        // sequence is `--sort-tables`' job, so neither falls through to it.
        Section::Package | Section::Root => None,
        _ if style.sort_keys => Some(Rule::Version),
        _ => None,
    }
}

/// `[[package]]` in a `Cargo.lock` is not a manifest's `[package]`, so the
/// canonical order is offered to a plain table only.
fn descend(section: Section, name: &str, array_of_tables: bool) -> Section {
    match (section, name) {
        (Section::Root | Section::Workspace, "package") if !array_of_tables => Section::Package,
        (Section::Root, "workspace") if !array_of_tables => Section::Workspace,
        (Section::Root | Section::Workspace, "features") => Section::Features,
        (Section::Root, "patch") => Section::Patch,
        (Section::Root, "target") if !array_of_tables => Section::Target,
        (Section::Target, _) if !array_of_tables => Section::TargetCfg,
        (Section::Root | Section::TargetCfg, name) if is_deps_section(name) => Section::Deps,

        (Section::Workspace, "dependencies") | (Section::Root, "replace") | (Section::Patch, _) => {
            Section::Deps
        }

        (Section::Deps, _) => Section::DepEntry,
        _ => Section::Other,
    }
}

fn is_target_array(name: &str) -> bool {
    matches!(name, "bin" | "example" | "test" | "bench")
}

fn sortable_array(section: Section, name: &str) -> bool {
    match section {
        Section::Features => true,
        Section::DepEntry => name == "features",
        Section::Package => matches!(name, "keywords" | "categories"),
        Section::Workspace => matches!(name, "members" | "default-members" | "exclude"),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    Body,
    Header,
}

impl Placement {
    fn of(item: &Item) -> Self {
        match item {
            Item::Table(table) if !table.is_dotted() => Self::Header,
            Item::ArrayOfTables(_) => Self::Header,
            Item::Value(_) | Item::Table(_) | Item::None => Self::Body,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Permutation {
    order: Vec<usize>,
    heads: Vec<bool>,
}

impl Permutation {
    fn is_identity(&self) -> bool {
        self.order.iter().copied().eq(0..self.order.len())
    }
}

fn reorder(
    table: &mut Table,
    source: &str,
    style: &TomlStyle,
    rule: Rule,
    guard: Guard<'_>,
) -> Vec<Handoff> {
    let names: Vec<String> = table.iter().map(|(name, _)| name.to_owned()).collect();

    if names.len() < 2 {
        return Vec::new();
    }

    let borrowed: Vec<&str> = names.iter().map(String::as_str).collect();
    let Plan {
        walls,
        seams,
        permutation,
        handoffs,
    } = plan(table, source, &borrowed, rule, style.sort_grouped, guard);

    if permutation.is_identity() {
        return Vec::new();
    }

    let mut blanks = Vec::new();

    take_body_blanks(
        table,
        source,
        &walls,
        &permutation.heads,
        &seams,
        &mut blanks,
    );

    let leading_comment = if table.is_dotted() && permutation.order[0] != 0 {
        take_first_leaf_comment(table, source)
    } else {
        None
    };

    let mut slots = Vec::new();

    for (((key, item), &head), seam) in table.iter_mut().zip(&permutation.heads).zip(&seams) {
        if !walls.contains(&key.get()) {
            let head = if head { first_position(item) } else { None };

            take_slots(
                item,
                source,
                head,
                seam_end(seam.as_ref(), Placement::Header),
                &mut slots,
            );
        }
    }

    slots.sort_by_key(|(position, _)| *position);

    let mut taken = Vec::with_capacity(names.len());

    for &index in &permutation.order {
        let entry = table
            .remove_entry(&names[index])
            .expect("key came from this table");

        taken.push(entry);
    }

    for (key, item) in taken {
        table.insert_formatted(&key, item);
    }

    if let Some(comment) = leading_comment {
        put_first_leaf_comment(table, source, &comment);
    }

    set_body_blanks(table, source, &walls, &mut blanks.into_iter());

    let mut slots = slots.into_iter();

    for (key, item) in table.iter_mut() {
        if !walls.contains(&key.get()) {
            assign_slots(item, source, &mut slots);
        }
    }
    handoffs
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Seam {
    placement: Placement,
    line: Vec<Step>,
    end: usize,
}

fn seam_end(seam: Option<&Seam>, placement: Placement) -> usize {
    seam.filter(|seam| seam.placement == placement)
        .map_or(0, |seam| seam.end)
}

struct Plan<'n> {
    walls: Vec<&'n str>,
    seams: Vec<Option<Seam>>,
    permutation: Permutation,
    handoffs: Vec<Handoff>,
}

fn plan<'n>(
    table: &Table,
    source: &str,
    names: &[&'n str],
    rule: Rule,
    grouped: bool,
    guard: Guard<'_>,
) -> Plan<'n> {
    let mut seams = seams_of(table, guard);
    let mut pinned = Vec::new();
    let mut cuts = Vec::new();

    loop {
        let frozen: Vec<&str> = names
            .iter()
            .copied()
            .zip(&seams)
            .filter(|(name, seam)| seam.is_none() && guard.touched(name))
            .map(|(name, _)| name)
            .collect();
        let bounds = Bounds {
            frozen,
            pinned: pinned.iter().map(|&at| names[at]).collect(),
            cuts: cuts.clone(),
        };
        let permutation = run_order(table, source, names, rule, grouped, &bounds, &seams);

        if permutation.is_identity() {
            return Plan {
                walls: bounds.walls(),
                seams,
                permutation,
                handoffs: Vec::new(),
            };
        }

        match crossing(table, &bounds, &permutation.heads) {
            Some(Crossing::Pin(straddling)) => {
                for at in straddling {
                    seams[at] = None;
                    pinned.push(at);
                }
            }

            Some(Crossing::Cut(at)) => cuts.push(at),

            None => {
                let walls = bounds.walls();

                match handoffs_of(table, &walls, &seams, &permutation.order) {
                    Ok(handoffs) => {
                        return Plan {
                            walls,
                            seams,
                            permutation,
                            handoffs,
                        };
                    }

                    Err(at) => seams[at] = None,
                }
            }
        }
    }
}

#[derive(Default)]
struct Bounds<'n> {
    frozen: Vec<&'n str>,
    pinned: Vec<&'n str>,
    cuts: Vec<usize>,
}

impl<'n> Bounds<'n> {
    fn ends_run(&self, name: &str, own: Placement, placement: Placement) -> bool {
        self.frozen.contains(&name) || (own == placement && self.pinned.contains(&name))
    }

    fn holds(&self, name: &str) -> bool {
        self.frozen.contains(&name) || self.pinned.contains(&name)
    }

    fn walls(&self) -> Vec<&'n str> {
        self.frozen.iter().chain(&self.pinned).copied().collect()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Crossing {
    Pin(Vec<usize>),
    Cut(usize),
}

struct HeaderSpan {
    index: usize,
    positions: Vec<isize>,
}

impl HeaderSpan {
    fn contains(&self, position: isize) -> bool {
        let lowest = self.positions.iter().min();
        let highest = self.positions.iter().max();

        lowest.is_some_and(|&lowest| lowest < position)
            && highest.is_some_and(|&highest| position < highest)
    }

    fn lies_above(&self, position: isize) -> bool {
        self.positions.iter().all(|&own| own > position)
    }
}

fn crossing(table: &Table, bounds: &Bounds<'_>, heads: &[bool]) -> Option<Crossing> {
    let mut runs: Vec<Vec<HeaderSpan>> = Vec::new();
    let mut fixed: Vec<isize> = Vec::new();

    for (index, (name, item)) in table.iter().enumerate() {
        if Placement::of(item) != Placement::Header {
            continue;
        }

        let positions: Vec<isize> = header_lines(name, item)
            .into_iter()
            .map(|(position, _)| position)
            .collect();

        if bounds.holds(name) {
            fixed.extend(positions);
            continue;
        }

        let span = HeaderSpan { index, positions };

        match runs.last_mut() {
            Some(run) if !heads[index] => run.push(span),
            _ => runs.push(vec![span]),
        }
    }

    for (at, run) in runs.iter().enumerate() {
        let mut foreign: Vec<isize> = runs
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != at)
            .flat_map(|(_, other)| other.iter().flat_map(|span| span.positions.iter().copied()))
            .chain(fixed.iter().copied())
            .collect();

        foreign.sort_unstable();

        let whole = HeaderSpan {
            index: run[0].index,
            positions: run
                .iter()
                .flat_map(|span| span.positions.iter().copied())
                .collect(),
        };
        let Some(&inside) = foreign.iter().find(|&&position| whole.contains(position)) else {
            continue;
        };

        let straddling: Vec<usize> = run
            .iter()
            .filter(|span| span.contains(inside))
            .map(|span| span.index)
            .collect();

        if !straddling.is_empty() {
            return Some(Crossing::Pin(straddling));
        }

        return Some(
            run.iter()
                .skip(1)
                .find(|span| span.lies_above(inside))
                .map_or_else(
                    || Crossing::Pin(run.iter().map(|span| span.index).collect()),
                    |span| Crossing::Cut(span.index),
                ),
        );
    }
    None
}

fn seams_of(table: &Table, guard: Guard<'_>) -> Vec<Option<Seam>> {
    table
        .iter()
        .map(|(name, item)| {
            if table.is_dotted() || !guard.touched(name) {
                return None;
            }

            let placement = Placement::of(item);
            let line = match placement {
                Placement::Body => first_body_line(name, item),
                Placement::Header => first_header_line(name, item),
            }?;
            let end = guard.seam(&line)?;

            Some(Seam {
                placement,
                line,
                end,
            })
        })
        .collect()
}

fn handoffs_of(
    table: &Table,
    walls: &[&str],
    seams: &[Option<Seam>],
    order: &[usize],
) -> Result<Vec<Handoff>, usize> {
    let entries: Vec<(&str, &Item)> = table.iter().collect();
    let mut handoffs = Vec::new();

    for (at, seam) in seams.iter().enumerate() {
        let Some(seam) = seam else {
            continue;
        };

        let (name, item) = entries[order[at]];

        let receiver = match seam.placement {
            Placement::Body => first_body_line(name, item),

            Placement::Header => {
                header_receiver(&entries, walls, &seam.line, &order[..at], (name, item))
            }
        }
        .ok_or(at)?;

        if receiver != seam.line {
            handoffs.push(Handoff::new(seam.line.clone(), receiver));
        }
    }
    Ok(handoffs)
}

fn header_receiver(
    entries: &[(&str, &Item)],
    walls: &[&str],
    line: &[Step],
    before: &[usize],
    (name, item): (&str, &Item),
) -> Option<Vec<Step>> {
    let unwalled = |&&(name, _): &&(&str, &Item)| !walls.contains(&name);
    let headers: Vec<(isize, Vec<Step>)> = entries
        .iter()
        .filter(unwalled)
        .flat_map(|&(name, item)| header_lines(name, item))
        .collect();
    let anchored = headers
        .iter()
        .find(|(_, path)| path.as_slice() == line)
        .map(|(position, _)| *position)?;

    let rank = headers
        .iter()
        .filter(|(position, _)| *position < anchored)
        .count();
    let ahead: usize = before
        .iter()
        .map(|&index| &entries[index])
        .filter(unwalled)
        .map(|&(name, item)| header_lines(name, item).len())
        .sum();

    if rank != ahead {
        return None;
    }
    header_lines(name, item)
        .into_iter()
        .next()
        .map(|(_, path)| path)
}

fn first_body_line(name: &str, item: &Item) -> Option<Vec<Step>> {
    let rest = match item {
        Item::Value(_) => Vec::new(),
        Item::Table(table) if table.is_dotted() => table
            .iter()
            .find_map(|(name, item)| first_body_line(name, item))?,
        Item::Table(_) | Item::ArrayOfTables(_) | Item::None => return None,
    };
    let mut line = vec![(Box::from(name), 0)];

    line.extend(rest);
    Some(line)
}

fn first_header_line(name: &str, item: &Item) -> Option<Vec<Step>> {
    header_lines(name, item)
        .into_iter()
        .min_by_key(|(position, _)| *position)
        .map(|(_, path)| path)
}

fn header_lines(name: &str, item: &Item) -> Vec<(isize, Vec<Step>)> {
    let mut out = Vec::new();

    collect_header_lines(name, item, &mut Vec::new(), &mut out);
    out
}

fn collect_header_lines(
    name: &str,
    item: &Item,
    path: &mut Vec<Step>,
    out: &mut Vec<(isize, Vec<Step>)>,
) {
    let tables: Vec<&Table> = match item {
        Item::Table(table) => vec![table],
        Item::ArrayOfTables(tables) => tables.iter().collect(),
        Item::Value(_) | Item::None => return,
    };

    for (index, table) in tables.into_iter().enumerate() {
        path.push((Box::from(name), index));

        if !table.is_dotted()
            && let Some(position) = table.position()
        {
            out.push((position, path.clone()));
        }

        for (name, item) in table {
            collect_header_lines(name, item, path, out);
        }

        path.pop();
    }
}

fn run_order(
    table: &Table,
    source: &str,
    names: &[&str],
    rule: Rule,
    grouped: bool,
    bounds: &Bounds<'_>,
    seams: &[Option<Seam>],
) -> Permutation {
    let mut order: Vec<usize> = (0..names.len()).collect();
    let mut heads = vec![false; names.len()];

    for placement in [Placement::Body, Placement::Header] {
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut open = false;

        for (index, (name, item)) in table.iter().enumerate() {
            let own = Placement::of(item);

            if bounds.ends_run(name, own, placement) {
                open = false;
                continue;
            }

            if own != placement {
                continue;
            }

            let starts = !open
                || seams[index].is_some()
                || bounds.cuts.contains(&index)
                || (grouped && opens_group(table, name, source));

            open = true;
            heads[index] = starts;
            match groups.last_mut() {
                Some(group) if !starts => group.push(index),
                _ => groups.push(vec![index]),
            }
        }

        for group in groups {
            let keys: Vec<&str> = group.iter().map(|&index| names[index]).collect();

            for (&at, offset) in group.iter().zip(rule.order(&keys)) {
                order[at] = group[offset];
            }
        }
    }
    Permutation { order, heads }
}

fn opens_group(table: &Table, name: &str, source: &str) -> bool {
    first_line_prefix(table, name, source)
        .is_some_and(|prefix| !split_detached(&prefix).0.is_empty())
}

fn first_line_prefix(table: &Table, name: &str, source: &str) -> Option<String> {
    let (key, item) = table.get_key_value(name)?;

    match item {
        Item::Value(_) => Some(raw_to_str(key.leaf_decor().prefix(), source).into_owned()),

        Item::Table(child) if child.is_dotted() => {
            let (first, _) = child.iter().next()?;

            first_line_prefix(child, first, source)
        }

        Item::Table(_) | Item::ArrayOfTables(_) => first_header(item)
            .map(|header| raw_to_str(header.decor().prefix(), source).into_owned()),
        Item::None => None,
    }
}

fn first_header(item: &Item) -> Option<&Table> {
    let mut headers = Vec::new();

    collect_headers(item, &mut headers);
    headers.into_iter().min_by_key(|header| header.position())
}

fn first_position(item: &Item) -> Option<isize> {
    first_header(item).and_then(Table::position)
}

fn collect_headers<'a>(item: &'a Item, out: &mut Vec<&'a Table>) {
    match item {
        Item::Table(table) => collect_subtree_headers(table, out),

        Item::ArrayOfTables(tables) => {
            for table in tables {
                collect_subtree_headers(table, out);
            }
        }

        Item::Value(_) | Item::None => {}
    }
}

fn collect_subtree_headers<'a>(table: &'a Table, out: &mut Vec<&'a Table>) {
    if !table.is_dotted() && table.position().is_some() {
        out.push(table);
    }

    for (_, item) in table {
        collect_headers(item, out);
    }
}

fn reorder_inline(table: &mut InlineTable, rule: Rule) {
    let names: Vec<String> = table.iter().map(|(name, _)| name.to_owned()).collect();

    if names.len() < 2 {
        return;
    }

    let borrowed: Vec<&str> = names.iter().map(String::as_str).collect();
    let order = rule.order(&borrowed);

    if order.iter().copied().eq(0..order.len()) {
        return;
    }

    let mut taken = Vec::with_capacity(order.len());

    for &index in &order {
        let entry = table
            .remove_entry(&names[index])
            .expect("key came from this table");

        taken.push(entry);
    }

    for (key, value) in taken {
        table.insert_formatted(&key, value);
    }
}

/// Reordering elements past an interior comment would move the comment away from
/// what it describes, so a commented array is left alone entirely.
fn sort_array(array: &mut Array, source: &str) {
    if array.len() < 2 || array_body_has_comment(array, source) {
        return;
    }

    let Some(values) = array.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
        return;
    };
    let order = Rule::Version.order(&values);

    if order.iter().copied().eq(0..order.len()) {
        return;
    }

    let mut taken: Vec<Option<Value>> = (0..array.len()).map(|_| Some(array.remove(0))).collect();

    for &index in &order {
        let value = taken[index].take().expect("each index is used once");

        array.push_formatted(value);
    }
}

fn sort_target_array(children: &mut ArrayOfTables, source: &str) {
    let names: Vec<String> = children
        .iter()
        .map(|child| {
            child
                .get("name")
                .and_then(Item::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect();

    if names.len() < 2 {
        return;
    }

    let borrowed: Vec<&str> = names.iter().map(String::as_str).collect();
    let order = Rule::Version.order(&borrowed);

    if order.iter().copied().eq(0..order.len()) {
        return;
    }

    let mut headers = Vec::new();

    for child in children.iter() {
        collect_subtree_headers(child, &mut headers);
    }

    let head = headers.into_iter().filter_map(Table::position).min();
    let mut slots = Vec::new();

    for child in children.iter_mut() {
        take_subtree_slots(child, source, head, 0, &mut slots);
    }

    slots.sort_by_key(|(position, _)| *position);

    let mut taken: Vec<Option<Table>> = (0..children.len())
        .map(|_| Some(children.remove(0)))
        .collect();

    for &index in &order {
        children.push(taken[index].take().expect("each index is used once"));
    }

    let mut slots = slots.into_iter();

    for child in children.iter_mut() {
        assign_subtree_slots(child, source, &mut slots);
    }
}

type Slot = (isize, String);

fn take_slots(
    item: &mut Item,
    source: &str,
    head: Option<isize>,
    seam: usize,
    out: &mut Vec<Slot>,
) {
    match item {
        Item::Table(table) => take_subtree_slots(table, source, head, seam, out),

        Item::ArrayOfTables(tables) => {
            for table in tables.iter_mut() {
                take_subtree_slots(table, source, head, seam, out);
            }
        }

        Item::Value(_) | Item::None => {}
    }
}

fn take_subtree_slots(
    table: &mut Table,
    source: &str,
    head: Option<isize>,
    seam: usize,
    out: &mut Vec<Slot>,
) {
    if !table.is_dotted()
        && let Some(position) = table.position()
    {
        let anchored = take_anchored(table.decor_mut(), source, head == Some(position), seam);

        out.push((position, anchored));
    }

    for (_, item) in table.iter_mut() {
        take_slots(item, source, head, seam, out);
    }
}

fn assign_slots(item: &mut Item, source: &str, slots: &mut impl Iterator<Item = Slot>) {
    match item {
        Item::Table(table) => assign_subtree_slots(table, source, slots),

        Item::ArrayOfTables(tables) => {
            for table in tables.iter_mut() {
                assign_subtree_slots(table, source, slots);
            }
        }

        Item::Value(_) | Item::None => {}
    }
}

fn assign_subtree_slots(table: &mut Table, source: &str, slots: &mut impl Iterator<Item = Slot>) {
    if !table.is_dotted()
        && table.position().is_some()
        && let Some((position, blank)) = slots.next()
    {
        table.set_position(Some(position));
        set_leading_blanks(table.decor_mut(), source, &blank);
    }

    for (_, item) in table.iter_mut() {
        assign_slots(item, source, slots);
    }
}

fn take_body_blanks(
    table: &mut Table,
    source: &str,
    skip: &[&str],
    heads: &[bool],
    seams: &[Option<Seam>],
    out: &mut Vec<String>,
) {
    for (((key, item), &head), seam) in table.iter_mut().zip(heads).zip(seams) {
        let mut pending_head = head;

        if !skip.contains(&key.get()) {
            let seam = seam_end(seam.as_ref(), Placement::Body);

            take_line_blanks(key, item, source, &mut pending_head, seam, out);
        }
    }
}

fn take_line_blanks(
    mut key: KeyMut<'_>,
    item: &mut Item,
    source: &str,
    head: &mut bool,
    seam: usize,
    out: &mut Vec<String>,
) {
    match item {
        Item::Value(_) => out.push(take_anchored(
            key.leaf_decor_mut(),
            source,
            mem::take(head),
            seam,
        )),

        Item::Table(child) if child.is_dotted() => {
            for (key, item) in child.iter_mut() {
                take_line_blanks(key, item, source, head, seam, out);
            }
        }

        Item::Table(_) | Item::ArrayOfTables(_) | Item::None => {}
    }
}

fn set_body_blanks(
    table: &mut Table,
    source: &str,
    skip: &[&str],
    blanks: &mut impl Iterator<Item = String>,
) {
    for (mut key, item) in table.iter_mut() {
        if skip.contains(&key.get()) {
            continue;
        }
        match item {
            Item::Value(_) => {
                if let Some(blank) = blanks.next() {
                    set_leading_blanks(key.leaf_decor_mut(), source, &blank);
                }
            }

            Item::Table(child) if child.is_dotted() => set_body_blanks(child, source, &[], blanks),
            _ => {}
        }
    }
}

fn split_blanks(prefix: &str) -> (&str, &str) {
    let mut rest = prefix;

    loop {
        let body = rest.trim_start_matches([' ', '\t']);

        match body.strip_prefix(['\n', '\r']) {
            Some(after) => rest = after,
            None => break,
        }
    }
    prefix.split_at(prefix.len() - rest.len())
}

fn split_detached(prefix: &str) -> (&str, &str) {
    let mut detached = 0;
    let mut line_start = 0;

    for (newline, _) in prefix.match_indices('\n') {
        if prefix[line_start..newline]
            .trim_matches([' ', '\t', '\r'])
            .is_empty()
        {
            detached = newline + 1;
        }

        line_start = newline + 1;
    }
    prefix.split_at(detached)
}

fn take_anchored(decor: &mut Decor, source: &str, head: bool, seam: usize) -> String {
    let prefix = raw_to_str(decor.prefix(), source).into_owned();
    let (anchored, rest) = if head {
        let detached = split_detached(&prefix).0.len();

        prefix
            .split_at_checked(detached.max(seam))
            .unwrap_or_else(|| split_detached(&prefix))
    } else {
        split_blanks(&prefix)
    };

    if anchored.is_empty() {
        return String::new();
    }

    let anchored = anchored.to_owned();

    decor.set_prefix(rest.to_owned());
    anchored
}

fn set_leading_blanks(decor: &mut Decor, source: &str, blanks: &str) {
    let current = raw_to_str(decor.prefix(), source);
    let updated = format!("{blanks}{}", split_blanks(&current).1);

    if current != updated {
        decor.set_prefix(updated);
    }
}

fn with_first_leaf<R>(table: &mut Table, apply: impl FnOnce(&mut Decor) -> R) -> Option<R> {
    let (mut key, item) = table.iter_mut().next()?;

    match item {
        Item::Value(_) => Some(apply(key.leaf_decor_mut())),
        Item::Table(child) if child.is_dotted() => with_first_leaf(child, apply),
        _ => None,
    }
}

fn take_first_leaf_comment(table: &mut Table, source: &str) -> Option<String> {
    with_first_leaf(table, |decor| {
        let prefix = raw_to_str(decor.prefix(), source).into_owned();
        let (blanks, comment) = split_blanks(&prefix);

        if !comment.contains('#') {
            return None;
        }

        let blanks = blanks.to_owned();
        let comment = comment.to_owned();

        decor.set_prefix(blanks);
        Some(comment)
    })
    .flatten()
}

fn put_first_leaf_comment(table: &mut Table, source: &str, comment: &str) {
    with_first_leaf(table, |decor| {
        let prefix = raw_to_str(decor.prefix(), source).into_owned();
        let (blanks, rest) = split_blanks(&prefix);
        let updated = format!("{blanks}{comment}{rest}");

        decor.set_prefix(updated);
    });
}

#[cfg(test)]
mod tests {
    use toml_edit::DocumentMut;

    use super::*;
    use crate::{toml_directive::Regions, toml_fmt::format_toml};

    fn style(build: impl FnOnce(&mut TomlStyle)) -> TomlStyle {
        let mut style = TomlStyle::default();

        build(&mut style);
        style
    }

    fn sorted(source: &str, style: &TomlStyle) -> String {
        let mut doc: DocumentMut = source.parse().expect("test input parses");

        sort_document(doc.as_table_mut(), source, style, GuardMut::default());
        doc.to_string()
    }

    fn keys(source: &str, style: &TomlStyle) -> Vec<String> {
        sorted(source, style)
            .parse::<DocumentMut>()
            .expect("output parses")
            .as_table()
            .iter()
            .map(|(key, _)| key.to_owned())
            .collect()
    }

    fn keys_of(rendered: &str, path: &str) -> Vec<String> {
        let doc: DocumentMut = rendered.parse().expect("output parses");
        let mut item = doc.as_item().clone();

        for segment in path.split('.').filter(|segment| !segment.is_empty()) {
            item = item.get(segment).expect("path exists").clone();
        }
        match item {
            Item::Table(table) => table.iter().map(|(key, _)| key.to_owned()).collect(),

            Item::Value(Value::InlineTable(table)) => {
                table.iter().map(|(key, _)| key.to_owned()).collect()
            }

            other => panic!("not a table: {other:?}"),
        }
    }

    // ------------------------------------------------------------------ rules

    #[test]
    fn version_order_is_not_lexicographic() {
        let keys = ["x-10", "x-9", "x-1"];

        assert_eq!(Rule::Version.order(&keys), vec![2, 1, 0]);
    }

    #[test]
    fn known_order_keeps_unknown_keys_where_they_were() {
        let keys = ["zzz", "version", "aaa", "name"];
        let order = Rule::Known(&["name", "version"]).order(&keys);

        assert_eq!(
            order.iter().map(|&index| keys[index]).collect::<Vec<_>>(),
            vec!["name", "version", "zzz", "aaa"]
        );
    }

    #[test]
    fn the_style_guide_puts_description_last_and_version_sorts_the_middle() {
        let keys = ["description", "edition-10", "name", "edition-9", "version"];
        let order = Rule::StyleGuidePackage.order(&keys);

        assert_eq!(
            order.iter().map(|&index| keys[index]).collect::<Vec<_>>(),
            vec!["name", "version", "edition-9", "edition-10", "description"]
        );
    }

    #[test]
    fn every_rule_is_a_permutation_of_its_input() {
        let keys = ["b", "name", "a", "description", "version"];

        for rule in [
            Rule::Version,
            Rule::Known(PACKAGE_ORDER),
            Rule::StyleGuidePackage,
        ] {
            let mut order = rule.order(&keys);

            order.sort_unstable();

            assert_eq!(order, (0..keys.len()).collect::<Vec<_>>(), "{rule:?}");
        }
    }

    #[test]
    fn a_rule_is_offered_only_when_its_own_switch_is_on() {
        assert!(rule_for(Section::Deps, &TomlStyle::default()).is_none());
        assert_eq!(
            rule_for(Section::Deps, &style(|style| style.sort_deps = true)),
            Some(Rule::Version)
        );
        assert_eq!(
            rule_for(Section::Package, &style(|style| style.sort_package = true)),
            Some(Rule::Known(PACKAGE_ORDER))
        );
        assert_eq!(
            rule_for(
                Section::Package,
                &style(|style| {
                    style.sort_package = true;
                    style.package_order = PackageOrder::StyleGuide;
                })
            ),
            Some(Rule::StyleGuidePackage)
        );
        assert_eq!(
            rule_for(
                Section::DepEntry,
                &style(|style| style.sort_dep_fields = true)
            ),
            Some(Rule::Known(DEP_ORDER))
        );
        assert_eq!(
            rule_for(
                Section::Features,
                &style(|style| style.sort_features = true)
            ),
            Some(Rule::Version)
        );
        assert_eq!(
            rule_for(Section::Root, &style(|style| style.sort_tables = true)),
            Some(Rule::Known(TABLE_ORDER))
        );
    }

    /// `--sort-keys` is the catch-all, and the two sections that own an order
    /// must not fall through to it or they would be sorted twice by two rules.
    #[test]
    fn sort_keys_does_not_reach_the_root_or_the_package_table() {
        let style = style(|style| style.sort_keys = true);

        assert!(rule_for(Section::Root, &style).is_none());
        assert!(rule_for(Section::Package, &style).is_none());
        assert_eq!(rule_for(Section::Other, &style), Some(Rule::Version));
        assert_eq!(rule_for(Section::DepEntry, &style), Some(Rule::Version));
    }

    // -------------------------------------------------------------- descent

    #[test]
    fn descent_names_each_section() {
        assert_eq!(descend(Section::Root, "package", false), Section::Package);
        assert_eq!(
            descend(Section::Root, "workspace", false),
            Section::Workspace
        );
        assert_eq!(
            descend(Section::Workspace, "package", false),
            Section::Package
        );
        assert_eq!(descend(Section::Root, "features", false), Section::Features);
        assert_eq!(descend(Section::Root, "patch", false), Section::Patch);
        assert_eq!(descend(Section::Root, "replace", false), Section::Deps);
        assert_eq!(descend(Section::Patch, "crates-io", false), Section::Deps);
        assert_eq!(descend(Section::Deps, "serde", false), Section::DepEntry);
        assert_eq!(
            descend(Section::DepEntry, "anything", false),
            Section::Other
        );
        assert_eq!(
            descend(Section::Root, "dev-dependencies", false),
            Section::Deps
        );
        assert_eq!(descend(Section::Root, "whatever", false), Section::Other);
    }

    /// A `Cargo.lock` writes `[[package]]`, which is a list of locked crates and
    /// not the manifest's `[package]`; giving it the canonical field order would
    /// rewrite a file cargo owns.
    #[test]
    fn an_array_of_tables_named_package_is_not_the_package_table() {
        assert_eq!(descend(Section::Root, "package", true), Section::Other);
        assert_eq!(descend(Section::Root, "workspace", true), Section::Other);
    }

    #[test]
    fn only_set_valued_arrays_are_sortable() {
        assert!(sortable_array(Section::Features, "anything"));
        assert!(sortable_array(Section::DepEntry, "features"));
        assert!(!sortable_array(Section::DepEntry, "default-features"));
        assert!(sortable_array(Section::Package, "keywords"));
        assert!(sortable_array(Section::Workspace, "members"));
        assert!(!sortable_array(Section::Root, "keywords"));
    }

    #[test]
    fn authors_is_never_sorted() {
        assert!(!sortable_array(Section::Package, "authors"));
        assert!(!sortable_array(Section::Workspace, "authors"));
    }

    #[test]
    fn package_include_and_exclude_are_ordered_patterns() {
        assert!(!sortable_array(Section::Package, "include"));
        assert!(!sortable_array(Section::Package, "exclude"));
    }

    #[test]
    fn a_negated_package_pattern_keeps_its_place() {
        let source = "[package]\ninclude = [\"src/**/*.rs\", \"!src/bin/secret.rs\", \"Cargo.toml\"]\n\n[workspace.package]\nexclude = [\"b\", \"!b/keep\", \"a\"]\n";

        assert_eq!(
            sorted(source, &style(|style| style.sort_arrays = true)),
            source
        );
    }

    #[test]
    fn target_arrays_are_the_cargo_target_kinds() {
        for name in ["bin", "example", "test", "bench"] {
            assert!(is_target_array(name), "{name}");
        }

        assert!(!is_target_array("lib"));
        assert!(!is_target_array("dependencies"));
    }

    // ------------------------------------------------------------- documents

    #[test]
    fn nothing_moves_with_every_switch_off() {
        let source = "[dependencies]\nzzz = \"1\"\naaa = \"2\"\n";

        assert_eq!(sorted(source, &TomlStyle::default()), source);
    }

    #[test]
    fn a_table_of_one_key_is_left_alone() {
        let source = "[dependencies]\nonly = \"1\"\n";

        assert_eq!(
            sorted(source, &style(|style| style.sort_deps = true)),
            source
        );
    }

    #[test]
    fn dependencies_are_version_sorted() {
        let rendered = sorted(
            "[dependencies]\nserde-10 = \"1\"\nserde-9 = \"1\"\nalpha = \"1\"\n",
            &style(|style| style.sort_deps = true),
        );

        assert_eq!(
            keys_of(&rendered, "dependencies"),
            ["alpha", "serde-9", "serde-10"]
        );
    }

    #[test]
    fn every_dependency_section_is_reached() {
        let style = style(|style| style.sort_deps = true);

        for section in [
            "dependencies",
            "dev-dependencies",
            "build-dependencies",
            "replace",
        ] {
            let rendered = sorted(&format!("[{section}]\nb = \"1\"\na = \"1\"\n"), &style);

            assert_eq!(keys_of(&rendered, section), ["a", "b"], "{section}");
        }
    }

    /// `[patch]` holds registries, and the dependency tables are one level
    /// further down than everywhere else.
    #[test]
    fn workspace_and_target_dependencies_are_dependency_sections() {
        let style = style(|style| style.sort_deps = true);

        for section in [
            "workspace.dependencies",
            "target.'cfg(unix)'.dependencies",
            "target.'cfg(unix)'.dev-dependencies",
            "target.'cfg(unix)'.build-dependencies",
        ] {
            let rendered = sorted(&format!("[{section}]\nb = \"1\"\na = \"1\"\n"), &style);
            let path = section.replace("'cfg(unix)'", "cfg(unix)");

            assert_eq!(keys_of(&rendered, &path), ["a", "b"], "{section}");
        }
    }

    #[test]
    fn a_dependencies_table_anywhere_else_is_not_a_dependency_section() {
        assert_eq!(
            descend(Section::Other, "dependencies", false),
            Section::Other
        );
        assert_eq!(
            descend(Section::Workspace, "dev-dependencies", false),
            Section::Other
        );
        assert_eq!(
            descend(Section::DepEntry, "dependencies", false),
            Section::Other
        );

        let source = "[package.metadata.tool.dependencies]\nb = \"1\"\na = \"1\"\n";

        assert_eq!(
            sorted(source, &style(|style| style.sort_deps = true)),
            source
        );
    }

    #[test]
    fn patch_sorts_one_level_down() {
        let rendered = sorted(
            "[patch.crates-io]\nzzz = { path = \"z\" }\naaa = { path = \"a\" }\n",
            &style(|style| style.sort_deps = true),
        );

        assert_eq!(keys_of(&rendered, "patch.crates-io"), ["aaa", "zzz"]);
    }

    #[test]
    fn the_package_table_takes_the_book_order() {
        let rendered = sorted(
            "[package]\ncustom = 1\nlicense = \"MIT\"\nname = \"x\"\nversion = \"1\"\n",
            &style(|style| style.sort_package = true),
        );
        let keys = keys_of(&rendered, "package");

        assert_eq!(&keys[..2], ["name", "version"]);
        assert_eq!(keys.last().unwrap(), "custom");
    }

    #[test]
    fn dependency_fields_take_the_canonical_order() {
        let rendered = sorted(
            "[dependencies.serde]\nfeatures = [\"derive\"]\nversion = \"1\"\n",
            &style(|style| style.sort_dep_fields = true),
        );

        assert_eq!(
            keys_of(&rendered, "dependencies.serde"),
            ["version", "features"]
        );
    }

    /// An inline table renders in map order, so `reorder_inline` is the only
    /// thing that can move its keys; the table path above uses a different one.
    #[test]
    fn an_inline_dependency_is_reordered_too() {
        let rendered = sorted(
            "[dependencies]\nserde = { features = [\"derive\"], version = \"1\" }\n",
            &style(|style| style.sort_dep_fields = true),
        );

        assert_eq!(
            keys_of(&rendered, "dependencies.serde"),
            ["version", "features"]
        );
    }

    #[test]
    fn feature_lists_are_sorted_as_sets() {
        let rendered = sorted(
            "[features]\nb = [\"z\", \"a\"]\na = []\n",
            &style(|style| {
                style.sort_features = true;
                style.sort_arrays = true;
            }),
        );

        assert_eq!(keys_of(&rendered, "features"), ["a", "b"]);
        assert!(
            rendered.find("\"a\"").unwrap() < rendered.find("\"z\"").unwrap(),
            "{rendered}"
        );
    }

    /// A comment inside an array is written against the element it sits by, so
    /// moving elements past it would change what it says.
    #[test]
    fn an_array_holding_a_comment_is_left_alone() {
        let source = "[features]\nb = [\n    # keep\n    \"z\",\n    \"a\",\n]\n";
        let rendered = sorted(source, &style(|style| style.sort_arrays = true));
        let index_z = rendered.find("\"z\"").unwrap();
        let index_a = rendered.find("\"a\"").unwrap();

        assert!(index_z < index_a, "{rendered}");
    }

    #[test]
    fn an_array_of_mixed_types_is_left_alone() {
        let source = "[features]\nb = [\"z\", 1]\n";

        assert_eq!(
            sorted(source, &style(|style| style.sort_arrays = true)),
            source
        );
    }

    #[test]
    fn target_arrays_are_sorted_by_name() {
        let rendered = sorted(
            "[[bin]]\nname = \"zzz\"\n\n[[bin]]\nname = \"aaa\"\n",
            &style(|style| style.sort_targets = true),
        );

        assert!(
            rendered.find("aaa").unwrap() < rendered.find("zzz").unwrap(),
            "{rendered}"
        );
    }

    #[test]
    fn the_document_sequence_is_the_canonical_one() {
        let rendered = sorted(
            "[dependencies]\na = \"1\"\n\n[package]\nname = \"x\"\n",
            &style(|style| style.sort_tables = true),
        );

        assert_eq!(keys(&rendered, &TomlStyle::default())[0], "package");
    }

    #[test]
    fn sort_keys_reaches_a_plain_table() {
        let rendered = sorted(
            "[whatever]\nzzz = 1\naaa = 2\n",
            &style(|style| style.sort_keys = true),
        );

        assert_eq!(keys_of(&rendered, "whatever"), ["aaa", "zzz"]);
    }

    /// `--sort-grouped` makes a blank line end a run, so each block keeps its
    /// size and its members are sorted only among themselves.
    #[test]
    fn a_blank_line_bounds_a_group() {
        let source = "[dependencies]\nzzz = \"1\"\nmmm = \"2\"\n\nbbb = \"3\"\naaa = \"4\"\n";
        let style = style(|style| {
            style.sort_deps = true;
            style.sort_grouped = true;
        });

        assert_eq!(
            keys_of(&sorted(source, &style), "dependencies"),
            ["mmm", "zzz", "aaa", "bbb"]
        );
    }

    #[test]
    fn without_grouping_a_blank_line_is_not_a_wall() {
        let source = "[dependencies]\nzzz = \"1\"\nmmm = \"2\"\n\nbbb = \"3\"\naaa = \"4\"\n";

        assert_eq!(
            keys_of(
                &sorted(source, &style(|style| style.sort_deps = true)),
                "dependencies"
            ),
            ["aaa", "bbb", "mmm", "zzz"]
        );
    }

    /// A `# fmt: off` region is written against the lines it fences, so sorting
    /// must not carry an entry out of it. Stated through `format_toml` because
    /// the wall is a `Guard`, which only the directive pass can build.
    #[test]
    fn a_frozen_entry_walls_the_sort() {
        let source = concat!(
            "[dependencies]\n",
            "zzz = \"1\"\n",
            "# fmt: off\n",
            "mmm = \"2\"\n",
            "# fmt: on\n",
            "aaa = \"3\"\n",
        );
        let out = format_toml(source, &style(|style| style.sort_deps = true)).expect("formats");

        assert_eq!(
            keys_of(&out, "dependencies"),
            ["zzz", "mmm", "aaa"],
            "{out}"
        );
    }

    #[test]
    fn entries_after_a_region_are_sorted_and_the_region_is_kept() {
        let source = concat!(
            "[dependencies]\n",
            "# fmt: off\n",
            "mmm   =   \"2\"\n",
            "# fmt: on\n",
            "zzz = \"1\"\n",
            "aaa = \"3\"\n",
        );
        let style = style(|style| style.sort_deps = true);

        let once = format_toml(source, &style).expect("formats");
        let twice = format_toml(&once, &style).expect("formats again");

        assert_eq!(
            once,
            concat!(
                "[dependencies]\n",
                "# fmt: off\n",
                "mmm   =   \"2\"\n",
                "# fmt: on\n",
                "aaa = \"3\"\n",
                "zzz = \"1\"\n",
            )
        );
        assert_eq!(twice, once);
    }

    #[test]
    fn a_comment_only_region_above_a_run_stays_above_it() {
        let source = concat!(
            "[dependencies]\n",
            "yyy = \"1\"\n",
            "bbb = \"2\"\n",
            "# fmt: off\n",
            "#   kept   as   written\n",
            "# fmt: on\n",
            "# about zzz\n",
            "zzz = \"1\"\n",
            "aaa = \"3\"\n",
        );
        let style = style(|style| style.sort_deps = true);

        let once = format_toml(source, &style).expect("formats");
        let twice = format_toml(&once, &style).expect("formats again");

        assert_eq!(
            once,
            concat!(
                "[dependencies]\n",
                "bbb = \"2\"\n",
                "yyy = \"1\"\n",
                "# fmt: off\n",
                "#   kept   as   written\n",
                "# fmt: on\n",
                "aaa = \"3\"\n",
                "# about zzz\n",
                "zzz = \"1\"\n",
            )
        );
        assert_eq!(twice, once);
    }

    fn sorted_past_a_region(source: &str, style: &TomlStyle) -> String {
        let once = format_toml(source, style).expect("formats");
        let twice = format_toml(&once, style).expect("formats again");

        assert_eq!(
            Regions::scan(&once).texts(&once),
            Regions::scan(source).texts(source)
        );
        assert_eq!(twice, once);
        once
    }

    #[test]
    fn a_run_with_a_dotted_entry_after_a_region_is_sorted() {
        let source = concat!(
            "[dependencies]\n",
            "# fmt: off\n",
            "mmm   =   \"2\"\n",
            "# fmt: on\n",
            "zzz = \"1\"\n",
            "aaa.version = \"3\"\n",
            "aaa.features = []\n",
        );

        assert_eq!(
            sorted_past_a_region(source, &style(|style| style.sort_deps = true)),
            concat!(
                "[dependencies]\n",
                "# fmt: off\n",
                "mmm   =   \"2\"\n",
                "# fmt: on\n",
                "aaa.version = \"3\"\n",
                "aaa.features = []\n",
                "zzz = \"1\"\n",
            )
        );
    }

    #[test]
    fn a_dotted_entry_just_after_a_region_hands_it_to_the_new_opener() {
        let source = concat!(
            "[dependencies]\n",
            "# fmt: off\n",
            "mmm   =   \"2\"\n",
            "# fmt: on\n",
            "# about zzz\n",
            "zzz.features = []\n",
            "zzz.version = \"1\"\n",
            "bbb.version = \"3\"\n",
            "aaa = \"1\"\n",
        );
        let style = style(|style| {
            style.sort_deps = true;
            style.sort_dep_fields = true;
        });

        assert_eq!(
            sorted_past_a_region(source, &style),
            concat!(
                "[dependencies]\n",
                "# fmt: off\n",
                "mmm   =   \"2\"\n",
                "# fmt: on\n",
                "aaa = \"1\"\n",
                "bbb.version = \"3\"\n",
                "# about zzz\n",
                "zzz.version = \"1\"\n",
                "zzz.features = []\n",
            )
        );
    }

    #[test]
    fn a_dotted_entry_that_keeps_the_region_keeps_its_first_line() {
        let source = concat!(
            "[dependencies]\n",
            "# fmt: off\n",
            "mmm   =   \"2\"\n",
            "# fmt: on\n",
            "aaa.features = []\n",
            "aaa.version = \"1\"\n",
            "zzz = \"1\"\n",
            "bbb = \"3\"\n",
        );
        let style = style(|style| {
            style.sort_deps = true;
            style.sort_dep_fields = true;
        });

        assert_eq!(
            sorted_past_a_region(source, &style),
            concat!(
                "[dependencies]\n",
                "# fmt: off\n",
                "mmm   =   \"2\"\n",
                "# fmt: on\n",
                "aaa.features = []\n",
                "aaa.version = \"1\"\n",
                "bbb = \"3\"\n",
                "zzz = \"1\"\n",
            )
        );
    }

    #[test]
    fn a_header_run_after_a_region_is_sorted() {
        let source = concat!(
            "[dependencies]\n",
            "# fmt: off\n",
            "mmm   =   \"2\"\n",
            "# fmt: on\n",
            "\n",
            "[dependencies.zzz]\n",
            "version = \"1\"\n",
            "\n",
            "[dependencies.aaa]\n",
            "version = \"3\"\n",
        );

        assert_eq!(
            sorted_past_a_region(source, &style(|style| style.sort_deps = true)),
            concat!(
                "[dependencies]\n",
                "# fmt: off\n",
                "mmm   =   \"2\"\n",
                "# fmt: on\n",
                "\n",
                "[dependencies.aaa]\n",
                "version = \"3\"\n",
                "\n",
                "[dependencies.zzz]\n",
                "version = \"1\"\n",
            )
        );
    }

    #[test]
    fn a_region_that_closes_above_a_header_stays_above_the_first_table() {
        let source = concat!(
            "# fmt: off\n",
            "[package]\n",
            "name   =   \"x\"\n",
            "# fmt: on\n",
            "[dev-dependencies]\n",
            "a = \"1\"\n",
            "\n",
            "[dependencies]\n",
            "b = \"1\"\n",
            "\n",
            "[features]\n",
            "default = []\n",
        );

        assert_eq!(
            sorted_past_a_region(source, &style(|style| style.sort_tables = true)),
            concat!(
                "# fmt: off\n",
                "[package]\n",
                "name   =   \"x\"\n",
                "# fmt: on\n",
                "[features]\n",
                "default = []\n",
                "\n",
                "[dependencies]\n",
                "b = \"1\"\n",
                "\n",
                "[dev-dependencies]\n",
                "a = \"1\"\n",
            )
        );
    }

    #[test]
    fn a_region_handed_to_a_nested_or_array_header_stays_in_place() {
        let source = concat!(
            "[a]\n",
            "# fmt: off\n",
            "y   =   2\n",
            "# fmt: on\n",
            "[[a.zzz]]\n",
            "q = 1\n",
            "[a.ccc.deep]\n",
            "s = 1\n",
            "[a.bbb]\n",
            "r = 1\n",
        );

        assert_eq!(
            sorted_past_a_region(source, &style(|style| style.sort_keys = true)),
            concat!(
                "[a]\n",
                "# fmt: off\n",
                "y   =   2\n",
                "# fmt: on\n",
                "[a.bbb]\n",
                "r = 1\n",
                "[a.ccc.deep]\n",
                "s = 1\n",
                "[[a.zzz]]\n",
                "q = 1\n",
            )
        );
    }

    #[test]
    fn a_document_with_no_directives_sorts_across_the_whole_table() {
        let source = "[dependencies]\nzzz = \"1\"\nmmm = \"2\"\naaa = \"3\"\n";
        let out = format_toml(source, &style(|style| style.sort_deps = true)).expect("formats");

        assert_eq!(keys_of(&out, "dependencies"), ["aaa", "mmm", "zzz"]);
    }

    #[test]
    fn a_detached_block_ends_at_the_last_blank_line() {
        assert_eq!(split_detached("# a\n\n# b\n"), ("# a\n\n", "# b\n"));
        assert_eq!(split_detached("\n# a\n"), ("\n", "# a\n"));
        assert_eq!(split_detached("# a\n \t\n    "), ("# a\n \t\n", "    "));
        assert_eq!(
            split_detached("# a\r\n\r\n# b\r\n"),
            ("# a\r\n\r\n", "# b\r\n")
        );
        assert_eq!(split_detached("# a\n"), ("", "# a\n"));
        assert_eq!(split_detached(""), ("", ""));
    }

    #[test]
    fn body_entries_and_headers_are_grouped_apart() {
        let source = concat!(
            "[dependencies]\n",
            "zzz = \"1\"\n",
            "\n",
            "nnn = \"2\"\n",
            "mmm = \"2\"\n",
            "[dependencies.bbb]\n",
            "v = 1\n",
            "[dependencies.aaa]\n",
            "v = 2\n",
        );
        let doc: DocumentMut = source.parse().expect("test input parses");
        let table = doc["dependencies"].as_table().expect("a table");
        let names: Vec<&str> = table.iter().map(|(name, _)| name).collect();

        let permutation = run_order(
            table,
            source,
            &names,
            Rule::Version,
            true,
            &Bounds::default(),
            &vec![None; names.len()],
        );

        assert_eq!(
            permutation,
            Permutation {
                order: vec![0, 2, 1, 4, 3],
                heads: vec![true, true, false, true, false],
            }
        );
    }

    #[test]
    fn a_group_heading_keeps_its_slot_while_the_group_is_sorted() {
        let source = "[dependencies]\na = \"1\"\n\n# heading\n\nzzz = \"1\"\nmmm = \"2\"\n";
        let style = style(|style| {
            style.sort_deps = true;
            style.sort_grouped = true;
        });

        assert_eq!(
            sorted(source, &style),
            "[dependencies]\na = \"1\"\n\n# heading\n\nmmm = \"2\"\nzzz = \"1\"\n"
        );
    }

    #[test]
    fn a_dotted_entry_keeps_its_detached_comment_above_its_attached_one() {
        let source = concat!(
            "[dependencies]\n",
            "aaa = \"1\"\n",
            "# detached\n",
            "\n",
            "# attached\n",
            "zzz.features = []\n",
            "zzz.version = \"1\"\n",
        );
        let style = style(|style| style.sort_dep_fields = true);

        let once = format_toml(source, &style).expect("formats");
        let twice = format_toml(&once, &style).expect("formats again");

        assert_eq!(
            once,
            concat!(
                "[dependencies]\n",
                "aaa = \"1\"\n",
                "# detached\n",
                "\n",
                "# attached\n",
                "zzz.version = \"1\"\n",
                "zzz.features = []\n",
            )
        );
        assert_eq!(twice, once);
    }

    #[test]
    fn a_table_whose_headers_straddle_a_group_keeps_its_place() {
        let source = "[x.a]\n[dependencies]\n\n[dev-dependencies]\n[x.b]\n";
        let style = style(|style| {
            style.sort_tables = true;
            style.sort_grouped = true;
        });

        assert_eq!(sorted(source, &style), source);
    }

    #[test]
    fn a_table_split_by_a_region_keeps_its_place_and_the_rest_sorts() {
        let source = "[x.b]\n[b]\n# fmt: off\n[a] # fmt: on\n[x.a]\n[c]\n[dependencies]\n";

        assert_eq!(
            sorted_past_a_region(source, &style(|style| style.sort_tables = true)),
            "[x.b]\n[b]\n# fmt: off\n[a] # fmt: on\n[x.a]\n[dependencies]\n[c]\n"
        );
    }

    #[test]
    fn a_frozen_header_between_two_tables_splits_their_run() {
        let source = "[t.w.a]\n[t.z]\n# fmt: off\n[t.w.b] # fmt: on\n[t.b]\n[t.a]\n";

        assert_eq!(
            sorted_past_a_region(source, &style(|style| style.sort_keys = true)),
            "[t.w.a]\n[t.z]\n# fmt: off\n[t.w.b] # fmt: on\n[t.a]\n[t.b]\n"
        );
    }
}
