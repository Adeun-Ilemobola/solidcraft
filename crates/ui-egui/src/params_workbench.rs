//! Generation 3 experimental workbench (Concept A: Split Workbench + Smart Search).
//! Isolated inside `ui-egui` with zero `solidcore/` or `doc`/`engine` edits.
use std::collections::{BTreeMap, HashSet};

use super::*;
use crate::ui_kit::browser::{
    Browser, BrowserState, Dragged, Drops, Event as BrowserEvent, FoldMemory, Node, NodeId, NodeMenu, Rename, Selectable, Style, Zone,
};
use solidcraft_theme::Tokens;

/// Formula / parameter-kind indicator column, registered right after `redesign::MEASURES`.
pub(super) const KIND: usize = 9;

/// Default opening width for full workbench layouts (strictly under `ui_layout`'s 900 pt ceiling).
pub(super) const DEFAULT_WIDTH: f32 = 880.0;
/// Compact side-dock width for Concept D's Live Tuner Deck (leaves >70% of 3D viewport open).
const TUNER_WIDTH: f32 = 420.0;

const SIDEBAR_WIDTH: f32 = 204.0;
const SPLIT_MIN_WIDTH: f32 = 640.0;
const TYPE_FILTER_WIDTH: f32 = 128.0;
const GROUP_DRAG_CLASS: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LayoutStyle {
    #[default]
    SplitWorkbench,
    SpreadsheetStudio,
    SubsystemTabs,
    LiveTuner,
}

pub(super) fn default_width(d: &ParamsDialog) -> f32 {
    if d.workbench.layout == LayoutStyle::LiveTuner && !d.workbench.tuner_expanded { TUNER_WIDTH } else { DEFAULT_WIDTH }
}

const NODE_ALL: NodeId = 1;
const NODE_DEFAULT: NodeId = 2;
const NODE_NAMED_DIMS: NodeId = 3;
const NODE_GROUP_BASE: NodeId = 1_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Scope {
    #[default]
    All,
    Default,
    Group(u64),
    NamedDimensions,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FilterChip {
    #[default]
    All,
    Formulas,
    Literals,
    Text,
    Unused,
    Errors,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowKind {
    Error,
    Driven,
    TextFormula,
    TextLiteral,
    Formula,
    Literal,
}

pub(super) struct State {
    pub layout: LayoutStyle,
    pub scope: Scope,
    pub include_subgroups: bool,
    pub chip: FilterChip,
    pub compact: bool,
    pub show_sidebar: bool,
    pub show_comment: bool,
    pub show_inspector: bool,
    pub wide_table: bool,
    /// Concept D dual-mode toggle: `false` = compact 420 pt Live Tuner Deck, `true` = 880 pt Full Table.
    pub tuner_expanded: bool,
    /// Most recently clicked or edited parameter name, displayed in Concept B's Bottom Inspector.
    pub inspected: Option<String>,
    /// Newly quick-added parameter `(band_salt, param_name)` waiting to focus its Name cell once drawn.
    pub focus_created: Option<(String, String)>,
    browser: BrowserState,
    tree_folds: FoldMemory,
}

impl Default for State {
    fn default() -> Self {
        Self {
            layout: LayoutStyle::SplitWorkbench,
            scope: Scope::All,
            include_subgroups: true,
            chip: FilterChip::All,
            compact: true,
            show_sidebar: true,
            show_comment: false,
            show_inspector: true,
            wide_table: false,
            tuner_expanded: false,
            inspected: None,
            focus_created: None,
            browser: BrowserState::default(),
            tree_folds: FoldMemory::default(),
        }
    }
}

impl State {
    pub(super) fn reset_document(&mut self) {
        self.scope = Scope::All;
        self.chip = FilterChip::All;
        self.inspected = None;
        self.focus_created = None;
        self.browser = BrowserState::default();
        self.tree_folds = FoldMemory::default();
    }

    pub(super) fn set_layout_name(&mut self, name: &str) {
        self.tuner_expanded = false;
        self.layout = match name {
            "concept-b" | "spreadsheet" | "spreadsheet-studio" => LayoutStyle::SpreadsheetStudio,
            "concept-c" | "tabs" | "subsystem-tabs" => LayoutStyle::SubsystemTabs,
            "concept-d" | "tuner" | "live-tuner" => LayoutStyle::LiveTuner,
            _ => LayoutStyle::SplitWorkbench,
        };
    }
}

fn tr(id: &'static str) -> &'static str {
    solidcraft_ui_text::tr_by_id(id)
}

/// Classify a parameter row so formulas, direct literals, text, driven dimensions, and errors
/// are visually distinguishable at a glance (#11978).
pub(super) fn row_kind(r: &Row) -> RowKind {
    if r.error.is_some() {
        return RowKind::Error;
    }
    if r.read_only {
        return RowKind::Driven;
    }
    if is_text_param(r) {
        return if solidcraft_engine::doc::text_params::is_built(&r.expression) { RowKind::TextFormula } else { RowKind::TextLiteral };
    }
    if is_numeric_formula(&r.expression) { RowKind::Formula } else { RowKind::Literal }
}

/// True when `expression` evaluates arithmetic, functions, or parameter references rather than
/// a direct numeric literal (with optional sign, decimal, simple fraction, or trailing unit).
fn is_numeric_formula(expression: &str) -> bool {
    let trimmed = expression.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !expr::references(trimmed).is_empty() {
        return true;
    }
    // Any function call, parentheses, or binary operator after a leading sign indicates a formula.
    if trimmed.contains('(') || trimmed.contains(')') {
        return true;
    }
    let body = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed).trim_start();
    // Strip a plain leading number (digits, decimal dot/comma, or mixed fraction like `2 1/8"`).
    let mut rest = body;
    let mut saw_digit = false;
    while let Some(ch) = rest.chars().next() {
        if ch.is_ascii_digit() || matches!(ch, '.' | ',') {
            saw_digit |= ch.is_ascii_digit();
            rest = &rest[ch.len_utf8()..];
        } else {
            break;
        }
    }
    if !saw_digit {
        return true;
    }
    let rest = rest.trim_start();
    if rest.is_empty() {
        return false;
    }
    // Check if the remainder contains an arithmetic operator (outside a unit like `g/cm^3`).
    if rest.contains(['+', '*', '^', '%']) || rest.starts_with(['-', '/']) {
        return true;
    }
    // Remaining text is a unit suffix (e.g. `mm`, `deg`, `in`, `"`, `°`, `cm³`), unless it starts
    // with a digit (e.g. mixed fraction `2 1/8 in`, which is still a literal value).
    if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        // Mixed fraction like `1/8 in` has only digits, `/`, spaces, and a trailing unit.
        return rest.contains(['+', '*', '^', '%', '(']);
    }
    false
}

pub(super) fn kind_column() -> ui_kit::GridColumn {
    let t = Tokens::get();
    ui_kit::GridColumn::new("kind", "", 0.0, ui_kit::CellKind::Custom).icon_only().min_content_width(t.control_height + t.space_6)
}

pub(super) fn kind_text(r: &Row) -> &'static str {
    match row_kind(r) {
        RowKind::Error => "!",
        RowKind::Driven => "ref",
        RowKind::TextFormula => "fxT",
        RowKind::TextLiteral => "T",
        RowKind::Formula => "fx",
        RowKind::Literal => "#",
    }
}

pub(super) fn draw_kind(ui: &mut egui::Ui, r: &Row) -> egui::Response {
    let t = Tokens::get();
    let kind = row_kind(r);
    let (badge, color, tip) = match kind {
        RowKind::Error => ("!", t.form_error, r.error.clone().unwrap_or_else(|| "Expression error".to_owned())),
        RowKind::Driven => ("ref", t.form_dim, "Driven (read-only) dimension".to_owned()),
        RowKind::TextFormula => ("fxT", t.form_primary, format!("Calculated text formula: {}", r.expression)),
        RowKind::TextLiteral => ("T", t.form_dim, "Text parameter".to_owned()),
        RowKind::Formula => ("fx", t.form_primary, format!("Calculated formula: {}", r.expression)),
        RowKind::Literal => ("#", t.form_dim, "Direct value".to_owned()),
    };
    let size = egui::vec2(ui.available_width().max(t.control_height), ui.available_height().max(t.space_16 + t.space_4));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let is_formula = matches!(kind, RowKind::Formula | RowKind::TextFormula | RowKind::Error);
        if is_formula {
            let pill =
                egui::Rect::from_center_size(rect.center(), egui::vec2((rect.width() - t.space_4).clamp(20.0, 30.0), t.font_small + t.space_4));
            let fill = if kind == RowKind::Error { t.form_error_fill } else { t.selected_bg };
            ui.painter().rect_filled(pill, t.radius_sm, fill);
        }
        let font = egui::FontId::monospace(t.font_small);
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, badge, font, color);
    }
    response.backing_on_hover_text(tip)
}

/// Group-aware smart search + quick-filter chip matching.
/// Supports multi-token AND search and compact prefixes: `fx:`, `lit:`, `text:`, `fav:`,
/// `unused:`, `err:`, `g:<group>`, `u:<unit>`, plus word-initial matching (`toodia`, `smh`).
pub(super) fn matches_row(d: &ParamsDialog, r: &Row) -> bool {
    matches_query(d, r) && matches_chip(d.workbench.chip, r)
}

pub(super) fn matches_query(d: &ParamsDialog, r: &Row) -> bool {
    let raw = d.filter.trim();
    if raw.is_empty() {
        return true;
    }
    let group_path = r.user_group.and_then(|id| d.group_paths.get(&id).map(String::as_str)).unwrap_or("");
    let default_label = if r.source == "user" && r.user_group.is_none() { tr("parameters.groups.default") } else { "" };
    for token in raw.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let matched = if let Some(rest) = lower.strip_prefix("fx:").or_else(|| lower.strip_prefix("formula:")) {
            matches!(row_kind(r), RowKind::Formula | RowKind::TextFormula)
                && (rest.is_empty() || plain_token_matches(r, group_path, default_label, rest))
        } else if let Some(rest) = lower.strip_prefix("lit:").or_else(|| lower.strip_prefix("val:")) {
            row_kind(r) == RowKind::Literal && (rest.is_empty() || plain_token_matches(r, group_path, default_label, rest))
        } else if let Some(rest) = lower.strip_prefix("text:") {
            is_text_param(r) && (rest.is_empty() || plain_token_matches(r, group_path, default_label, rest))
        } else if let Some(rest) = lower.strip_prefix("fav:") {
            r.favorite && (rest.is_empty() || plain_token_matches(r, group_path, default_label, rest))
        } else if let Some(rest) = lower.strip_prefix("unused:") {
            r.readers.is_empty() && (rest.is_empty() || plain_token_matches(r, group_path, default_label, rest))
        } else if let Some(rest) = lower.strip_prefix("err:") {
            r.error.is_some() && (rest.is_empty() || plain_token_matches(r, group_path, default_label, rest))
        } else if let Some(rest) = lower.strip_prefix("g:").or_else(|| lower.strip_prefix("group:")) {
            rest.is_empty()
                || group_path.to_ascii_lowercase().contains(rest)
                || default_label.to_ascii_lowercase().contains(rest)
                || r.group.to_ascii_lowercase().contains(rest)
        } else if let Some(rest) = lower.strip_prefix("u:").or_else(|| lower.strip_prefix("unit:")) {
            rest.is_empty() || r.unit.to_ascii_lowercase().contains(rest) || unit_label(&r.unit).to_ascii_lowercase().contains(rest)
        } else {
            plain_token_matches(r, group_path, default_label, &lower)
        };
        if !matched {
            return false;
        }
    }
    true
}

fn plain_token_matches(r: &Row, group_path: &str, default_label: &str, lower: &str) -> bool {
    let leaf = r.name.rsplit_once('.').map_or(r.name.as_str(), |(_, leaf)| leaf);
    r.matches(lower)
        || group_path.to_ascii_lowercase().contains(lower)
        || default_label.to_ascii_lowercase().contains(lower)
        || solidcraft_engine::doc::name_words_match(leaf, lower)
}

fn matches_chip(chip: FilterChip, r: &Row) -> bool {
    match chip {
        FilterChip::All => true,
        FilterChip::Formulas => matches!(row_kind(r), RowKind::Formula | RowKind::TextFormula),
        FilterChip::Literals => row_kind(r) == RowKind::Literal,
        FilterChip::Text => is_text_param(r),
        FilterChip::Unused => r.readers.is_empty(),
        FilterChip::Errors => r.error.is_some(),
    }
}

/// Generate a collision-free default parameter name numbered by the parameters in `target_group`
/// (or global user parameters when added outside a specific group).
pub(super) fn next_default_param_name(app: &SolveApp, d: &ParamsDialog, target_group: Option<u64>) -> String {
    let doc = &app.session.doc;
    let total_user = doc.params.iter().filter(|p| !p.model).count() + doc.text_params.len();
    let group_info = target_group.and_then(|gid| {
        let group = d.user_groups.iter().find(|g| g.id == gid)?;
        let count = d.listed.as_ref().map_or(0, |(_, rows)| rows.iter().filter(|r| r.source == "user" && r.user_group == Some(gid)).count());
        Some((group.namespace, d.group_paths.get(&gid).cloned(), count))
    });
    let taken = |name: &str| {
        doc.param(name).is_some()
            || doc.text_param(name).is_some()
            || doc.is_driven_param(name)
            || doc.features.iter().any(|f| f.param_names.iter().any(|n| n == name))
    };
    if let Some((true, Some(prefix), group_count)) = group_info {
        let start = group_count.saturating_add(1);
        for offset in 0..10_000usize {
            let n = start.saturating_add(offset);
            let long = format!("{prefix}.param_{n}");
            let candidate = if long.len() <= 64 { long } else { format!("{prefix}.p{n}") };
            if candidate.len() <= 64 && !taken(&candidate) {
                return candidate;
            }
        }
        return format!("{prefix}.p1");
    }
    let start = match group_info {
        Some((_, _, group_count)) => group_count.saturating_add(1),
        None => total_user.saturating_add(1),
    };
    for offset in 0..10_000usize {
        let n = start.saturating_add(offset);
        let candidate = format!("param_{n}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    "param_1".to_owned()
}

/// Immediately create a new parameter with a numbered default name and `0` expression inside
/// `target_group` in one atomic undoable step, then open its Name cell for instant renaming.
fn quick_add_parameter(app: &mut SolveApp, d: &mut ParamsDialog, target_group: Option<u64>) {
    let name = next_default_param_name(app, d, target_group);
    let mut steps: Vec<(&'static str, Value)> = Vec::new();
    steps.push(("parameters.add", json!({"name": name, "expression": "0"})));
    if let Some(gid) = target_group {
        let is_ns = d.user_groups.iter().any(|g| g.id == gid && g.namespace);
        if !is_ns {
            steps.push(("parameters.group.assign", json!({"name": name, "group": gid})));
        }
    }
    match app.run_as_one(&steps) {
        Ok(()) => {
            d.error = None;
            d.clear_add();
            let salt = target_group.map_or_else(|| "user".to_owned(), |id| format!("user-group:{id}"));
            d.bands.insert(salt.clone(), true);
            // If an active filter/type filter would hide the newly created numeric literal `0`, clear it.
            if !d.filter.trim().is_empty() || !matches!(d.workbench.chip, FilterChip::All | FilterChip::Literals | FilterChip::Unused) {
                d.filter.clear();
                d.workbench.chip = FilterChip::All;
            }
            d.redesign.selected.clear();
            d.redesign.selected.insert(name.clone());
            d.workbench.inspected = Some(name.clone());
            d.workbench.focus_created = Some((salt, name));
        }
        Err(err) => {
            d.error = Some(err);
        }
    }
}

/// Top workbench toolbar: single-line primary navigation + smart search + compact type filter dropdown.
/// Keeps natural width strictly <= 880 pt so `ui_layout` passes on default open.
pub(super) fn toolbar(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, all: &[Row]) {
    let view = d.redesign.view;
    d.redesign.selected.retain(|name| all.iter().any(|r| r.name == *name && view.includes(r)));
    // Keep scope valid if a group was deleted or undone.
    if let Scope::Group(id) = d.workbench.scope
        && !d.user_groups.iter().any(|g| g.id == id)
    {
        d.workbench.scope = Scope::All;
    }

    let views = [redesign::View::Favorites, redesign::View::Groups, redesign::View::Dimensions];
    let mut counts = [0usize; 3];
    for row in all.iter().filter(|r| matches_row(d, r)) {
        for (count, page) in counts.iter_mut().zip(views) {
            *count += usize::from(page.includes(row));
        }
    }

    let mut selected = view as usize;
    if header_row(app, ui, d, all, &counts, &mut selected)
        && let Some(next) = views.get(selected)
        && redesign::finish_view_edit(app, ui.ctx(), d, all)
    {
        d.redesign.view = *next;
        d.reset_scroll = true;
        d.redesign.naming = None;
        d.renaming = None;
        d.redesign.selected.clear();
        d.forget_grids(ui.ctx());
    }

    crate::scenario::publish_count("params:favorites:count", counts[0] as f64);
    crate::scenario::publish_count("params:groups:count", counts[1] as f64);
    crate::scenario::publish_count("params:dimensions:count", counts[2] as f64);
    crate::scenario::publish_count("params:named:count", counts[1] as f64);
    if let Some(rect) = crate::scenario::rect_of("params:view:groups") {
        crate::scenario::publish_target("params:view:named", rect);
    }

    if d.redesign.view == redesign::View::Dimensions {
        ui_kit::text(ui, tr("parameters.groups.dimensions_hint"), ui_kit::Text::Hint("dimensions_hint"));
    }
}

fn filter_dropdown(ui: &mut egui::Ui, d: &mut ParamsDialog, all: &[Row]) {
    let view = d.redesign.view;
    let base: Vec<&Row> = all.iter().filter(|r| view.includes(r) && matches_query(d, r)).collect();
    let total = base.len();
    let formulas = base.iter().filter(|r| matches_chip(FilterChip::Formulas, r)).count();
    let literals = base.iter().filter(|r| matches_chip(FilterChip::Literals, r)).count();
    let texts = base.iter().filter(|r| matches_chip(FilterChip::Text, r)).count();
    let unused = base.iter().filter(|r| matches_chip(FilterChip::Unused, r)).count();
    let errors = base.iter().filter(|r| matches_chip(FilterChip::Errors, r)).count();

    let button_label = match d.workbench.chip {
        FilterChip::All => "Type: All ▾".to_owned(),
        FilterChip::Formulas => format!("Formulas ({formulas}) ▾"),
        FilterChip::Literals => format!("Values ({literals}) ▾"),
        FilterChip::Text => format!("Text ({texts}) ▾"),
        FilterChip::Unused => format!("Unused ({unused}) ▾"),
        FilterChip::Errors => format!("Errors ({errors}) ▾"),
    };
    let _names = solidcraft_ui_text::resolved_labels();
    let t = Tokens::get();
    let btn = ui
        .allocate_ui_with_layout(
            egui::vec2(TYPE_FILTER_WIDTH, t.control_height),
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| ui_kit::button(ui, &button_label, ui_kit::Button::Normal),
        )
        .inner;
    crate::scenario::publish_handle("params:wb:type_filter", btn.rect.center());
    let btn = btn.backing_on_hover_text("Filter by parameter type (All, Formulas, Values, Text, Unused, Errors / Unknown)");

    let make_item = |id: &str, label: String, chip: FilterChip| {
        let mut item = ui_kit::Item::action(id, &label, "");
        item.checked = Some(d.workbench.chip == chip);
        item.radio = true;
        item
    };
    let mut items = vec![
        make_item("chip:all", format!("All ({total})"), FilterChip::All),
        make_item("chip:formulas", format!("Formulas ({formulas})"), FilterChip::Formulas),
        make_item("chip:literals", format!("Values ({literals})"), FilterChip::Literals),
        make_item("chip:text", format!("Text ({texts})"), FilterChip::Text),
        make_item("chip:unused", format!("Unused ({unused})"), FilterChip::Unused),
        make_item("chip:errors", format!("Errors / Unknown ({errors})"), FilterChip::Errors),
    ];
    if !d.filter.trim().is_empty() || d.workbench.chip != FilterChip::All || d.workbench.scope != Scope::All {
        items.push(ui_kit::Item::sep());
        items.push(ui_kit::Item::action("chip:reset", "Reset all filters", ""));
    }

    if let Some(picked) = ui_kit::Menu::button_items(&btn, &items) {
        match picked.id.as_str() {
            "chip:all" => d.workbench.chip = FilterChip::All,
            "chip:formulas" => d.workbench.chip = FilterChip::Formulas,
            "chip:literals" => d.workbench.chip = FilterChip::Literals,
            "chip:text" => d.workbench.chip = FilterChip::Text,
            "chip:unused" => d.workbench.chip = FilterChip::Unused,
            "chip:errors" => d.workbench.chip = FilterChip::Errors,
            "chip:reset" => {
                d.filter.clear();
                d.workbench.chip = FilterChip::All;
                d.workbench.scope = Scope::All;
                d.reset_scroll = true;
            }
            _ => {}
        }
    }
}

fn header_row(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, all: &[Row], counts: &[usize], selected: &mut usize) -> bool {
    let labels = [tr!("Favorites"), tr!("parameters.groups.tab"), tr!("parameters.redesign.dimensions")];
    let pages = ui_kit::PageSwitch::new("parameter_pages", &labels).counts(counts).targets(&[
        "params:view:favorites",
        "params:view:groups",
        "params:view:dimensions",
    ]);
    let t = Tokens::get();
    let avail = ui.available_width();
    let narrow = avail < t.control_height * 21.0;
    let actions = [
        ("parameters.redesign.export_json", "export_tray", "json"),
        ("parameters.redesign.export_csv", "export_tray", "csv"),
        ("parameters.redesign.import", "import_tray", ""),
    ];
    let natural_page_width = pages.width(ui);
    let icons_only = avail < 1140.0;
    let labelled_width: f32 = actions.iter().map(|(label, icon, _)| ui_kit::icon_label_width(ui, tr(label), Some(icon), false)).sum();
    let actions_width = if icons_only { t.control_height * actions.len() as f32 } else { labelled_width };
    let dropdown_w = if matches!(d.redesign.view, redesign::View::Groups | redesign::View::Favorites) { TYPE_FILTER_WIDTH } else { 0.0 };
    let search_target = if narrow { t.space_24 * 4.5 } else { t.space_24 * 6.8 };
    let extra_tools = t.control_height * 2.0 + t.form_close_size + dropdown_w + t.space_6 * 9.0;
    let stacked = natural_page_width + search_target + actions_width + extra_tools > avail;

    // Report a bounded header width so the dialog defaults cleanly within <= 880 pt.
    d.redesign.header_width = (DEFAULT_WIDTH - t.space_12 * 2.0 - t.space_16).max(t.form_card_width * 2.0);

    let mut changed = false;
    let mut pages = Some(pages);
    if stacked && let Some(switch) = pages.take() {
        changed = switch.show(ui, selected);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_6;
        if let Some(switch) = pages {
            changed = ui.allocate_ui(egui::vec2(natural_page_width, t.control_height + t.space_2), |ui| switch.show(ui, selected)).inner;
        }
        let more = ui_kit::compact_button(ui, "…", tr!("parameters.redesign.actions"), true, false);
        crate::scenario::publish_target("params:header:actions", more.rect);
        ui_kit::Container::new(ui.ctx(), ui_kit::Surface::Popup).menu(&more).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(
            |ui| {
                let ranges = ui_kit::checkbox(ui, tr!("parameters.redesign.cell_ranges"), &mut d.redesign.ranges);
                crate::scenario::publish_target("params:cell_ranges", ranges.rect);
                if ranges.changed() {
                    d.forget_grids(ui.ctx());
                }
                let compact = ui_kit::checkbox(ui, "Compact rows", &mut d.workbench.compact);
                if compact.changed() {
                    d.forget_grids(ui.ctx());
                }
                if d.redesign.view == redesign::View::Groups && d.workbench.layout == LayoutStyle::SplitWorkbench {
                    let _ = ui_kit::checkbox(ui, "Show group tree", &mut d.workbench.show_sidebar);
                }
                if d.workbench.layout == LayoutStyle::SpreadsheetStudio
                    || (d.workbench.layout == LayoutStyle::LiveTuner && d.workbench.tuner_expanded)
                {
                    let _ = ui_kit::checkbox(ui, "Show bottom inspector", &mut d.workbench.show_inspector);
                }
                let comment_col = ui_kit::checkbox(ui, "Show Comment column", &mut d.workbench.show_comment);
                if comment_col.changed() {
                    d.forget_grids(ui.ctx());
                }
                ui_kit::divider(ui, "wb_layout_choice");
                let _names = solidcraft_ui_text::resolved_labels();
                let mut picked_layout: Option<(LayoutStyle, bool)> = None;
                let mut is_a = d.workbench.layout == LayoutStyle::SplitWorkbench;
                if ui_kit::checkbox(ui, "Layout A: Split Workbench", &mut is_a).changed() && is_a {
                    picked_layout = Some((LayoutStyle::SplitWorkbench, false));
                }
                let mut is_b = d.workbench.layout == LayoutStyle::SpreadsheetStudio;
                if ui_kit::checkbox(ui, "Layout B: Spreadsheet Studio", &mut is_b).changed() && is_b {
                    picked_layout = Some((LayoutStyle::SpreadsheetStudio, true));
                }
                let mut is_c = d.workbench.layout == LayoutStyle::SubsystemTabs;
                if ui_kit::checkbox(ui, "Layout C: Subsystem Sheet Tabs", &mut is_c).changed() && is_c {
                    picked_layout = Some((LayoutStyle::SubsystemTabs, false));
                }
                let mut is_d = d.workbench.layout == LayoutStyle::LiveTuner;
                if ui_kit::checkbox(ui, "Layout D: Dual-Mode Live Tuner", &mut is_d).changed() && is_d {
                    picked_layout = Some((LayoutStyle::LiveTuner, false));
                }
                if let Some((target, reset_scope)) = picked_layout {
                    d.workbench.layout = target;
                    d.workbench.tuner_expanded = false;
                    if reset_scope {
                        d.workbench.scope = Scope::All;
                    }
                    ui.ctx().data_mut(|m| m.remove::<f32>(egui::Id::unique("sc_params_width")));
                    d.forget_grids(ui.ctx());
                }
                ui_kit::divider(ui, "wb_component_group");
                let _ = ui_kit::checkbox(ui, tr!("parameters.group_by_component"), &mut app.preferences.params_group_by_component);
                if d.redesign.selected.len() >= 2 {
                    ui_kit::divider(ui, "bulk_naming");
                    let selected_rows: Vec<_> = all.iter().filter(|r| d.redesign.selected.contains(&r.name)).collect();
                    redesign::name_prefix(app, ui, d, &selected_rows);
                }
            },
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = t.space_6;
            let tuner_compact = d.workbench.layout == LayoutStyle::LiveTuner && !d.workbench.tuner_expanded;

            if d.workbench.layout == LayoutStyle::LiveTuner {
                let label = if d.workbench.tuner_expanded { "Live Tuner" } else { "Full Table" };
                let tip = if d.workbench.tuner_expanded {
                    "Snap back to compact 420 pt Live Tuner Deck beside the 3D viewport"
                } else {
                    "Expand to full 880 pt Spreadsheet Studio table"
                };
                let toggle = ui_kit::button(ui, label, ui_kit::Button::Small).backing_on_hover_text(tip);
                crate::scenario::publish_handle("params:wb:tuner_expand", toggle.rect.center());
                if toggle.clicked() {
                    d.workbench.tuner_expanded = !d.workbench.tuner_expanded;
                    ui.ctx().data_mut(|m| m.remove::<f32>(egui::Id::unique("sc_params_width")));
                    d.forget_grids(ui.ctx());
                }
            }

            if !tuner_compact {
                // Right-most: Import / Export actions
                for (label, icon, ext) in actions {
                    let label = tr(label);
                    let response = if icons_only {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(t.control_height, t.control_height), egui::Sense::hover());
                        ui_kit::icon_button_at(ui, rect, icon, label)
                    } else {
                        ui_kit::icon_label_button(ui, label, icon, true, false)
                    };
                    let key = if ext.is_empty() { "params:import".to_owned() } else { format!("params:export_{ext}") };
                    crate::scenario::publish_target(&key, response.rect);
                    let response = if icons_only { response } else { response.backing_on_hover_text(label) };
                    if response.clicked() {
                        if ext.is_empty() {
                            app.pick_open_command("parameters.import", json!({}), IMPORT_TYPES);
                        } else {
                            app.pick_save_command(&format!("parameters.{ext}"), &[ext], "parameters.export", json!({"format":ext}));
                        }
                    }
                }

                // Density toggle (compact / regular)
                let density_glyph = if d.workbench.compact { "≡" } else { "☰" };
                let density_tip = if d.workbench.compact { "Switch to regular row spacing" } else { "Switch to compact rows" };
                let density = ui_kit::compact_toggle(ui, density_glyph, density_tip, true, d.workbench.compact);
                crate::scenario::publish_handle("params:wb:density", density.rect.center());
                if density.clicked() {
                    d.workbench.compact = !d.workbench.compact;
                    d.forget_grids(ui.ctx());
                }
            }

            // Sidebar toggle (Concept A only; Concept B places its Inspector toggle in its action bar)
            if d.redesign.view == redesign::View::Groups && d.workbench.layout == LayoutStyle::SplitWorkbench && avail >= SPLIT_MIN_WIDTH {
                let tip = if d.workbench.show_sidebar { "Hide group tree" } else { "Show group tree" };
                let toggle = ui_kit::compact_toggle(ui, "◧", tip, true, d.workbench.show_sidebar);
                crate::scenario::publish_handle("params:wb:sidebar", toggle.rect.center());
                if toggle.clicked() {
                    d.workbench.show_sidebar = !d.workbench.show_sidebar;
                }
            }

            // Compact type filter dropdown right beside Search (Values / Text / Formulas / Unused / Errors)
            if matches!(d.redesign.view, redesign::View::Groups | redesign::View::Favorites) {
                filter_dropdown(ui, d, all);
            }

            // Smart search field (fills available middle space cleanly)
            let avail_search = (ui.available_width() - t.space_6).max(t.space_24 * 3.0);
            let search_w = if tuner_compact { avail_search } else { search_target.min(avail_search) };
            ui.allocate_ui(egui::vec2(search_w, t.control_height), |ui| {
                let id = ui.make_persistent_id("parameter_filter");
                let response = ui_kit::search_field(ui, id, &mut d.filter, "Search parameters…");
                crate::scenario::publish_target("dialog:Filter", response.rect);
                let _ = response.backing_on_hover_text(
                    "Smart search: matches name, word starts (toodia), group path, formula, comment.\nOptional prefixes: g:servo  fx:  lit:  text:  fav:  u:mm  unused:  err:",
                );
            });
        });
        changed
    })
    .inner
}

/// Main workbench content: dispatches Concept A (Split Workbench), Concept B (Spreadsheet Studio),
/// Concept C (Subsystem Sheet Tabs), or Concept D (Dual-Mode Live Tuner).
pub(super) fn body(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, sections: &Sections<'_>, name_floor: f32, all: &[Row]) {
    if d.workbench.layout == LayoutStyle::LiveTuner && !d.workbench.tuner_expanded && d.redesign.view == redesign::View::Favorites {
        live_tuner_favorites_body(app, ui, d, &sections.favorites);
        return;
    }

    if d.redesign.view != redesign::View::Groups {
        let show_fav_inspector = matches!(d.workbench.layout, LayoutStyle::SpreadsheetStudio | LayoutStyle::LiveTuner)
            && d.redesign.view == redesign::View::Favorites
            && d.workbench.show_inspector
            && d.redesign.compact.is_none()
            && !sections.favorites.is_empty();
        workbench_table(app, ui, d, sections, name_floor, all, None);
        if show_fav_inspector {
            ui.add_space(Tokens::get().space_6);
            inspector_drawer(app, ui, d, &sections.favorites);
        }
        return;
    }

    match d.workbench.layout {
        LayoutStyle::SpreadsheetStudio => {
            spreadsheet_studio_body(app, ui, d, sections, name_floor, all);
            return;
        }
        LayoutStyle::SubsystemTabs => {
            subsystem_tabs_body(app, ui, d, sections, name_floor, all);
            return;
        }
        LayoutStyle::LiveTuner => {
            if d.workbench.tuner_expanded {
                spreadsheet_studio_body(app, ui, d, sections, name_floor, all);
            } else {
                live_tuner_body(app, ui, d, sections);
            }
            return;
        }
        LayoutStyle::SplitWorkbench => {}
    }

    let avail = ui.available_width();
    let split = d.workbench.show_sidebar && avail >= SPLIT_MIN_WIDTH;
    if !split {
        narrow_scope_strip(app, ui, d, sections);
        let scoped = scoped_bands(d, sections);
        workbench_table(app, ui, d, sections, name_floor, all, Some(scoped));
        return;
    }

    let t = Tokens::get();
    let gap = t.space_8;
    let sidebar_w = SIDEBAR_WIDTH.min((avail * 0.28).max(168.0));
    let table_w = (avail - sidebar_w - gap).max(320.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui_with_layout(egui::vec2(sidebar_w, ui.available_height()), egui::Layout::top_down(egui::Align::Min), |ui| {
            group_tree_sidebar(ui, d, sections);
        });
        ui.allocate_ui_with_layout(egui::vec2(table_w, ui.available_height()), egui::Layout::top_down(egui::Align::Min), |ui| {
            scope_header_bar(app, ui, d, sections, table_w);
            let scoped = scoped_bands(d, sections);
            workbench_table(app, ui, d, sections, name_floor, all, Some(scoped));
        });
    });
}

/// Concept C: Subsystem Sheet Tabs — workbook-style horizontal group tabs + contextual sub-sheet bar
/// + full-width focused spreadsheet table + quiet summary footer.
fn subsystem_tabs_body(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, sections: &Sections<'_>, name_floor: f32, all: &[Row]) {
    let t = Tokens::get();
    let (all_count, default_count, totals, named_dims) = subtree_counts(d, sections);
    let groups_snapshot = d.user_groups.clone();
    let paths_snapshot = d.group_paths.clone();

    let active_root = match d.workbench.scope {
        Scope::Group(gid) => ancestor_chain(&groups_snapshot, gid).first().map(|g| g.id),
        _ => None,
    };

    ui.add_space(t.space_4);

    // Row 1: Root subsystem sheet tab strip (horizontally scrollable on narrow cards / many groups)
    ui_kit::CardSurface(t)
        .frame()
        .fill(t.field)
        .outer_margin(egui::Margin::ZERO)
        .inner_margin(egui::Margin::symmetric(t.space_6 as i8, t.space_4 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::ScrollArea::horizontal().id_salt("wb_sheet_tabs").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(
                ui,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = t.space_4;
                        let all_tab = sheet_tab(
                            ui,
                            "list",
                            "All",
                            all_count,
                            d.workbench.scope == Scope::All,
                            false,
                            false,
                            "Show every parameter group together",
                        );
                        crate::scenario::publish_handle("params:wb:tab:all", all_tab.rect.center());
                        if all_tab.clicked() {
                            d.workbench.scope = Scope::All;
                            d.reset_scroll = true;
                        }

                        let def_tab = sheet_tab(
                            ui,
                            "folder",
                            "Default",
                            default_count,
                            d.workbench.scope == Scope::Default,
                            false,
                            false,
                            "Unassigned user parameters",
                        );
                        crate::scenario::publish_handle("params:wb:tab:default", def_tab.rect.center());
                        if def_tab.clicked() {
                            d.workbench.scope = Scope::Default;
                            d.reset_scroll = true;
                        }

                        for group in groups_snapshot.iter().filter(|g| g.parent.is_none()) {
                            let label = if group.namespace { format!("{}.", group.name) } else { group.name.clone() };
                            let count = totals.get(&group.id).copied().unwrap_or(0);
                            let active = active_root == Some(group.id);
                            let tip = if group.namespace {
                                format!("Namespace sheet `{label}` — click to switch, right-click to manage")
                            } else {
                                format!("Folder sheet `{label}` — click to switch, right-click to manage")
                            };
                            let tab = sheet_tab(ui, "folder", &label, count, active, group.namespace, false, &tip);
                            crate::scenario::publish_handle(&format!("params:wb:tab:group:{}", group.id), tab.rect.center());
                            if tab.clicked() {
                                d.workbench.scope = Scope::Group(group.id);
                                d.workbench.include_subgroups = true;
                                d.reset_scroll = true;
                            }
                            redesign::group_menu(d, &tab, group.id);
                        }

                        if named_dims > 0 {
                            let dim_tab = sheet_tab(
                                ui,
                                "dimension",
                                "Dimensions",
                                named_dims,
                                d.workbench.scope == Scope::NamedDimensions,
                                false,
                                false,
                                "Model dimensions given custom names",
                            );
                            crate::scenario::publish_handle("params:wb:tab:dimensions", dim_tab.rect.center());
                            if dim_tab.clicked() {
                                d.workbench.scope = Scope::NamedDimensions;
                                d.reset_scroll = true;
                            }
                        }

                        let add_grp =
                            ui_kit::icon_label_button(ui, "Group", "plus", true, false).backing_on_hover_text(tr!("cmd.parameters.group.create"));
                        crate::scenario::publish_handle("params:user-group:create", add_grp.rect.center());
                        if add_grp.clicked() {
                            d.error = None;
                            d.group_name = Some(redesign::new_group_draft(None, false));
                        }
                    });
                },
            );
        });

    // Row 2 (contextual): Subgroup strip when active root group has nested children
    if let Some(root_id) = active_root
        && let Some(root_group) = groups_snapshot.iter().find(|g| g.id == root_id)
    {
        let descendants: Vec<_> = {
            let set = descendants_of(&groups_snapshot, root_id);
            groups_snapshot.iter().filter(|g| g.id != root_id && set.contains(&g.id)).collect()
        };
        if !descendants.is_empty() {
            ui.add_space(t.space_4);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = t.space_4;
                inline_dim(ui, "Sub-sheets:");
                let root_label = if root_group.namespace { format!("{}.", root_group.name) } else { root_group.name.clone() };
                let all_in_root = sheet_tab(
                    ui,
                    "list",
                    &format!("All in {root_label}"),
                    totals.get(&root_id).copied().unwrap_or(0),
                    d.workbench.scope == Scope::Group(root_id) && d.workbench.include_subgroups,
                    false,
                    true,
                    "Show this group and all nested subgroups",
                );
                crate::scenario::publish_handle("params:wb:subtab:all", all_in_root.rect.center());
                if all_in_root.clicked() {
                    d.workbench.scope = Scope::Group(root_id);
                    d.workbench.include_subgroups = true;
                    d.reset_scroll = true;
                }

                let direct_count = sections.users.iter().filter(|r| r.source == "user" && r.user_group == Some(root_id)).count();
                let direct_tab = sheet_tab(
                    ui,
                    "folder",
                    "Direct only",
                    direct_count,
                    d.workbench.scope == Scope::Group(root_id) && !d.workbench.include_subgroups,
                    root_group.namespace,
                    true,
                    "Show only parameters directly in this root group",
                );
                crate::scenario::publish_handle("params:wb:subtab:direct", direct_tab.rect.center());
                if direct_tab.clicked() {
                    d.workbench.scope = Scope::Group(root_id);
                    d.workbench.include_subgroups = false;
                    d.reset_scroll = true;
                }

                for child in &descendants {
                    let full_path = paths_snapshot.get(&child.id).map(String::as_str).unwrap_or(&child.name);
                    let short = full_path
                        .strip_prefix(&format!("{}.", root_group.name))
                        .or_else(|| full_path.strip_prefix(&format!("{}/", root_group.name)))
                        .unwrap_or(&child.name);
                    let label = if child.namespace { format!("{short}.") } else { short.to_owned() };
                    let count = totals.get(&child.id).copied().unwrap_or(0);
                    let active = d.workbench.scope == Scope::Group(child.id);
                    let tip = format!("Subgroup `{full_path}` — click to focus, right-click to manage");
                    let sub_tab = sheet_tab(ui, "folder", &label, count, active, child.namespace, true, &tip);
                    crate::scenario::publish_handle(&format!("params:wb:tab:group:{}", child.id), sub_tab.rect.center());
                    if sub_tab.clicked() {
                        d.workbench.scope = Scope::Group(child.id);
                        d.workbench.include_subgroups = true;
                        d.reset_scroll = true;
                    }
                    redesign::group_menu(d, &sub_tab, child.id);
                }

                let add_sub = ui_kit::button(ui, "+ Subgroup", ui_kit::Button::Small).backing_on_hover_text(tr!("parameters.hierarchy.child"));
                if add_sub.clicked() {
                    let parent_id = match d.workbench.scope {
                        Scope::Group(gid) => gid,
                        _ => root_id,
                    };
                    let parent_ns = groups_snapshot.iter().find(|g| g.id == parent_id).is_some_and(|g| g.namespace);
                    d.error = None;
                    d.group_name = Some(redesign::new_group_draft(Some(parent_id), parent_ns));
                }
            });
        }
    }

    // Contextual sheet summary + instant "+ Add parameter" strip
    let scoped = scoped_bands(d, sections);
    let shown_rows: usize = scoped.iter().map(|b| b.rows.len()).sum();
    let shown_formulas: usize =
        scoped.iter().flat_map(|b| b.rows.iter()).filter(|r| matches!(row_kind(r), RowKind::Formula | RowKind::TextFormula)).count();
    let shown_favs: usize = scoped.iter().flat_map(|b| b.rows.iter()).filter(|r| r.favorite).count();

    ui.add_space(t.space_4);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_6;
        match d.workbench.scope {
            Scope::All => {
                inline_strong(ui, "All Sheets");
            }
            Scope::Default => {
                inline_strong(ui, tr("parameters.groups.default"));
                inline_tag(ui, "Folder", false);
            }
            Scope::NamedDimensions => {
                inline_strong(ui, tr("parameters.groups.dimensions"));
            }
            Scope::Group(gid) => {
                let path = paths_snapshot.get(&gid).map(String::as_str).unwrap_or("Group");
                let is_ns = groups_snapshot.iter().find(|g| g.id == gid).is_some_and(|g| g.namespace);
                let title = if is_ns { format!("{path}.") } else { path.to_owned() };
                inline_strong(ui, &title);
                inline_tag(ui, if is_ns { "Namespace" } else { "Folder" }, is_ns);
            }
        }
        let param_word = if shown_rows == 1 { "parameter" } else { "parameters" };
        let formula_word = if shown_formulas == 1 { "formula" } else { "formulas" };
        let fav_word = if shown_favs == 1 { "favorite" } else { "favorites" };
        let summary = format!("{shown_rows} {param_word} · {shown_formulas} {formula_word} · {shown_favs} {fav_word}");
        inline_dim(ui, &summary);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !matches!(d.workbench.scope, Scope::NamedDimensions) {
                let target = match d.workbench.scope {
                    Scope::Group(gid) => Some(gid),
                    _ => None,
                };
                let add = ui_kit::icon_label_button(ui, tr!("ui.add_parameter"), "plus", true, false);
                crate::scenario::publish_handle("params:wb:add_scoped", add.rect.center());
                if add.clicked() {
                    quick_add_parameter(app, d, target);
                }
            }
        });
    });

    workbench_table(app, ui, d, sections, name_floor, all, Some(scoped));
}

#[allow(clippy::too_many_arguments)]
fn sheet_tab(ui: &mut egui::Ui, icon: &str, label: &str, count: usize, active: bool, is_ns: bool, small: bool, tip: &str) -> egui::Response {
    let t = Tokens::get();
    let height = if small { t.control_height - t.space_4 } else { t.control_height };
    let font_size = if small { t.font_small } else { t.font_label };
    let label_ink = t.form_ink;
    let count_ink = if active { t.form_primary } else { t.form_dim };
    let icon_ink = if active { t.form_primary } else { t.form_dim };

    let label_galley = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(font_size), label_ink);
    let count_galley = ui.painter().layout_no_wrap(count.to_string(), egui::FontId::proportional(t.font_small), count_ink);
    let icon_size = if small { 12.0 } else { 14.0 };
    let pad_l = if is_ns { t.space_8 + 3.0 } else { t.space_8 };
    let pad_r = t.space_8;
    let width = pad_l + icon_size + t.space_4 + label_galley.size().x + t.space_6 + count_galley.size().x + pad_r;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if active {
            t.selected_bg
        } else if response.hovered() {
            t.hover
        } else {
            t.control_fill
        };
        let stroke = if active { t.control_border_stroke(t.form_primary) } else { t.control_border_stroke(t.control_border) };
        ui.painter().rect(rect, t.control_radius, fill, stroke, egui::StrokeKind::Inside);
        if is_ns {
            let bar = egui::Rect::from_min_size(egui::pos2(rect.left() + 3.0, rect.top() + 4.0), egui::vec2(2.5, (rect.height() - 8.0).max(4.0)));
            ui.painter().rect_filled(bar, 1.5, t.form_primary);
        }
        let icon_rect =
            egui::Rect::from_center_size(egui::pos2(rect.left() + pad_l + icon_size * 0.5, rect.center().y), egui::vec2(icon_size, icon_size));
        crate::icons::paint_ink(ui.painter(), icon_rect, icon, icon_ink);
        let label_pos = egui::pos2(icon_rect.right() + t.space_4, rect.center().y - label_galley.size().y * 0.5);
        ui.painter().galley(label_pos, label_galley, label_ink);
        let count_pos = egui::pos2(rect.right() - pad_r - count_galley.size().x, rect.center().y - count_galley.size().y * 0.5);
        ui.painter().galley(count_pos, count_galley, count_ink);
    }
    response.backing_on_hover_text(tip)
}

/// Concept D (Compact Side-Dock Mode): Dual-Mode Live Tuner Deck — sleek 420 pt grouped slider &
/// formula control cards built to sit unobstructed beside the 3D viewport, with 1-click expand to 880 pt.
fn live_tuner_body(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, sections: &Sections<'_>) {
    let t = Tokens::get();
    ui.add_space(t.space_4);
    narrow_scope_strip(app, ui, d, sections);
    ui.add_space(t.space_6);

    let groups_snapshot = d.user_groups.clone();
    let paths_snapshot = d.group_paths.clone();
    let bands = scoped_bands(d, sections);

    for band in bands {
        let gid = group_id(&band.key);
        let is_ns = gid.and_then(|id| groups_snapshot.iter().find(|g| g.id == id)).is_some_and(|g| g.namespace);
        let ns_prefix = gid.filter(|_| is_ns).and_then(|id| paths_snapshot.get(&id).cloned());
        let open = *d.bands.entry(band.key.clone()).or_insert(true);

        let (toggled, add_here, header_resp) =
            tuner_group_header(ui, &band.label, band.rows.len(), open, is_ns, band.depth, gid.is_some() || band.key == "user");
        if let Some(id) = gid {
            crate::scenario::publish_handle(&format!("params:user-group:{id}"), header_resp.rect.center());
            redesign::group_menu(d, &header_resp, id);
        }
        if toggled {
            d.bands.insert(band.key.clone(), !open);
        }
        if add_here {
            quick_add_parameter(app, d, gid);
        }

        if open {
            if band.rows.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(t.space_12 + band.depth as f32 * t.space_12);
                    inline_dim(ui, "Empty group — click + to add a parameter");
                });
                ui.add_space(t.space_4);
            } else {
                for r in band.rows {
                    tuner_param_card(app, ui, d, r, ns_prefix.as_deref(), band.depth);
                }
            }
        }
        ui.add_space(t.space_4);
    }
}

/// Concept D Favorites view when in compact 420 pt Live Tuner mode: renders Favorites directly as
/// tactile slider/formula tuner cards without needing a separate expand step.
fn live_tuner_favorites_body(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, favorites: &[&Row]) {
    let t = Tokens::get();
    ui.add_space(t.space_4);
    ui.horizontal(|ui| {
        inline_strong(ui, "Pinned Favorites");
        inline_dim(ui, &format!("({} live controls)", favorites.len()));
    });
    ui.add_space(t.space_4);
    for &r in favorites {
        tuner_param_card(app, ui, d, r, None, 0);
    }
}

fn tuner_group_header(
    ui: &mut egui::Ui,
    label: &str,
    count: usize,
    open: bool,
    is_ns: bool,
    depth: usize,
    can_add: bool,
) -> (bool, bool, egui::Response) {
    let t = Tokens::get();
    let indent = (depth as f32 * t.space_12).min(t.space_24 * 2.0);
    let mut toggled = false;
    let mut add_here = false;
    let mut header_resp: Option<egui::Response> = None;

    ui.horizontal(|ui| {
        if indent > 0.0 {
            ui.add_space(indent);
        }
        let avail_w = (ui.available_width() - if can_add { t.form_close_size + t.space_4 } else { 0.0 }).max(120.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(avail_w, t.control_height - t.space_2), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            if resp.hovered() {
                ui.painter().rect_filled(rect, t.radius_sm, t.hover);
            }
            let chevron = if open { "▾" } else { "›" };
            let chev_pos = egui::pos2(rect.left() + t.space_4, rect.center().y);
            ui.painter().text(chev_pos, egui::Align2::LEFT_CENTER, chevron, egui::FontId::proportional(t.font_small), t.form_dim);

            let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + t.space_16 + t.space_4, rect.center().y), egui::vec2(14.0, 14.0));
            crate::icons::paint_ink(ui.painter(), icon_rect, "folder", if is_ns { t.form_primary } else { t.form_dim });

            let title_galley = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(t.font_label), t.form_ink);
            let title_pos = egui::pos2(icon_rect.right() + t.space_6, rect.center().y - title_galley.size().y * 0.5);
            let title_end = title_pos.x + title_galley.size().x;
            ui.painter().galley(title_pos, title_galley, t.form_ink);

            let mut badge_x = title_end + t.space_6;
            if is_ns {
                let ns_galley = ui.painter().layout_no_wrap("ns".to_owned(), egui::FontId::proportional(t.font_small), t.form_primary);
                let pill = egui::Rect::from_min_size(
                    egui::pos2(badge_x, rect.center().y - (ns_galley.size().y + 2.0) * 0.5),
                    egui::vec2(ns_galley.size().x + t.space_6, ns_galley.size().y + 2.0),
                );
                ui.painter().rect_filled(pill, t.radius_sm, t.selected_bg);
                ui.painter().galley(egui::pos2(pill.left() + t.space_3, pill.center().y - ns_galley.size().y * 0.5), ns_galley, t.form_primary);
                badge_x = pill.right() + t.space_4;
            }
            let count_galley = ui.painter().layout_no_wrap(count.to_string(), egui::FontId::proportional(t.font_small), t.form_dim);
            ui.painter().galley(egui::pos2(badge_x, rect.center().y - count_galley.size().y * 0.5), count_galley, t.form_dim);
        }
        if resp.clicked() {
            toggled = true;
        }
        header_resp = Some(resp);

        if can_add {
            let add_btn = ui_kit::compact_button(ui, "+", &format!("Add parameter in {label}"), true, false);
            if add_btn.clicked() {
                add_here = true;
            }
        }
    });

    let fallback = header_resp.unwrap_or_else(|| ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()));
    (toggled, add_here, fallback)
}

fn tuner_param_card(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, r: &Row, ns_prefix: Option<&str>, depth: usize) {
    let t = Tokens::get();
    let kind = row_kind(r);
    let indent = (depth as f32 * t.space_12).min(t.space_24 * 2.0);
    let shown_name = ns_prefix.and_then(|prefix| r.name.strip_prefix(&format!("{prefix}."))).filter(|leaf| !leaf.is_empty()).unwrap_or(&r.name);
    let tip = if r.comment.trim().is_empty() { r.name.clone() } else { format!("{}\n{}", r.name, r.comment.trim()) };

    ui_kit::CardSurface(t)
        .frame()
        .fill(t.field)
        .outer_margin(egui::Margin { left: indent as i8, right: 0, top: 0, bottom: t.space_4 as i8 })
        .inner_margin(egui::Margin::symmetric(t.space_8 as i8, t.space_6 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // Line 1: Star + Kind badge + Name + right-aligned evaluated value & usage count
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.space_4;
                let star = if r.favorite { "★" } else { "☆" };
                let fav_btn = ui_kit::compact_toggle(ui, star, "Favourite", true, r.favorite);
                crate::scenario::publish_handle(&format!("param:star:{}", r.name), fav_btn.rect.center());
                if fav_btn.clicked() {
                    d.error = app.run("parameters.favorite", json!({"name": r.name, "favorite": !r.favorite})).err();
                }

                inline_tag(ui, kind_text(r), matches!(kind, RowKind::Formula | RowKind::TextFormula | RowKind::Error));

                let name_rich = egui::RichText::new(shown_name).font(egui::FontId::proportional(t.font_label)).strong().color(t.form_ink);
                let name_resp = ui.add(egui::Label::new(name_rich).truncate()).backing_on_hover_text(&tip);
                crate::scenario::publish_handle(&format!("param:name:{}", r.name), name_resp.rect.center());

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = t.space_4;
                    if !r.readers.is_empty() {
                        let used = format!("{}×", r.readers.len());
                        let used_rich = egui::RichText::new(used).font(egui::FontId::proportional(t.font_small)).color(t.form_dim);
                        let _ = ui.add(egui::Label::new(used_rich).extend()).backing_on_hover_text(format!("Used by: {}", r.readers.join(", ")));
                    }
                    let val_text = show_value(r);
                    let val_rich = egui::RichText::new(val_text).font(egui::FontId::monospace(t.font_small)).color(if r.error.is_some() {
                        t.form_error
                    } else {
                        t.form_ink
                    });
                    ui.add(egui::Label::new(val_rich).extend());
                });
            });

            ui.add_space(t.space_4);

            // Line 2: Direct numeric literal -> compact field + full-width live slider;
            // Formula / text -> full-width expression field + optional compact dependency trace.
            let mut expr_now = d.editing.get(&r.name).cloned().unwrap_or_else(|| r.expression.clone());
            let edit_id = ui.make_persistent_id(("wb_tuner_expr", &r.name));
            let mut commit_expr = false;

            if !r.read_only && kind == RowKind::Literal && !is_text_param(r) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = t.space_8;
                    let field_w = 86.0_f32.min(ui.available_width() * 0.34);
                    ui.allocate_ui(egui::vec2(field_w, t.control_height), |ui| {
                        let resp = ui_kit::cell_editor(ui, edit_id, &mut expr_now, "Value", r.error.is_some());
                        if resp.changed() {
                            d.editing.insert(r.name.clone(), expr_now.clone());
                        }
                        if enter_for(ui, resp.has_focus() || resp.lost_focus()) || resp.lost_focus() {
                            commit_expr = true;
                        }
                    });

                    let numeric_text = expr_now.trim().strip_suffix(&r.unit).unwrap_or(expr_now.trim()).trim();
                    if let Ok(mut value) = numeric_text.parse::<f64>()
                        && value.is_finite()
                    {
                        let extent = value.abs().max(10.0) * 2.0;
                        let slider_w = (ui.available_width() - t.space_2).max(90.0);
                        ui.allocate_ui(egui::vec2(slider_w, t.control_height), |ui| {
                            let slider_resp = ui_kit::slider(
                                ui,
                                &mut value,
                                0.0..=extent,
                                ui_kit::Slider { format: |v| format!("{v:.2}"), show_value: false, ..Default::default() },
                            );
                            crate::scenario::publish_handle(&format!("params:wb:tuner_slider:{}", r.name), slider_resp.rect.center());
                            if slider_resp.changed() {
                                expr_now = if r.unit.is_empty() { format!("{value:.2}") } else { format!("{value:.2} {}", r.unit) };
                                d.editing.insert(r.name.clone(), expr_now.clone());
                                if slider_resp.drag_stopped() || slider_resp.clicked() || !ui.input(|i| i.pointer.any_down()) {
                                    commit_expr = true;
                                }
                            }
                        });
                    }
                });
            } else if !r.read_only {
                let resp = ui_kit::cell_editor(ui, edit_id, &mut expr_now, "Expression", r.error.is_some());
                if resp.changed() {
                    d.editing.insert(r.name.clone(), expr_now.clone());
                }
                if enter_for(ui, resp.has_focus() || resp.lost_focus()) || resp.lost_focus() {
                    commit_expr = true;
                }
                if matches!(kind, RowKind::Formula | RowKind::TextFormula) {
                    let reads: Vec<String> = if is_text_param(r) {
                        solidcraft_engine::doc::text_params::references(&r.expression)
                    } else {
                        expr::references(&r.expression)
                    };
                    if !reads.is_empty() || !r.readers.is_empty() {
                        ui.add_space(t.space_2);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = t.space_4;
                            if !reads.is_empty() {
                                inline_dim(ui, &format!("Reads: {}", reads.join(", ")));
                            }
                            if !r.readers.is_empty() {
                                let sep = if reads.is_empty() { "" } else { "·  " };
                                inline_dim(ui, &format!("{sep}Used by: {}", r.readers.join(", ")));
                            }
                        });
                    }
                }
            } else {
                let mono = egui::RichText::new(&r.expression).font(egui::FontId::monospace(t.font_small)).color(t.form_dim);
                ui.add(egui::Label::new(mono).truncate());
            }

            if commit_expr && expr_now != r.expression && app.preferences.parameters_apply_live {
                match app.run("parameters.change", json!({"name": r.name, "expression": expr_now})) {
                    Ok(_) => {
                        d.editing.remove(&r.name);
                        d.error = None;
                    }
                    Err(err) => {
                        d.error = Some(err);
                    }
                }
            }
        });
}

/// Concept B: Grouped Spreadsheet Studio — full-width dense table + quick group controls + pinned Bottom Inspector Drawer.
fn spreadsheet_studio_body(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, sections: &Sections<'_>, name_floor: f32, all: &[Row]) {
    let t = Tokens::get();
    let formula_count = sections.users.iter().filter(|r| matches!(row_kind(r), RowKind::Formula | RowKind::TextFormula)).count();
    let avail = ui.available_width();
    ui.add_space(t.space_4);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_6;
        let create = ui_kit::icon_label_button(ui, tr!("cmd.parameters.group.create"), "folder", true, false);
        crate::scenario::publish_handle("params:user-group:create", create.rect.center());
        if create.clicked() {
            d.error = None;
            d.group_name = Some(redesign::new_group_draft(None, false));
        }
        let add = ui_kit::icon_label_button(ui, tr!("ui.add_parameter"), "plus", true, false);
        crate::scenario::publish_handle("params:wb:add_scoped", add.rect.center());
        if add.clicked() {
            quick_add_parameter(app, d, None);
        }
        if !d.user_groups.is_empty() {
            let expand = ui_kit::button(ui, "Expand all", ui_kit::Button::Small);
            if expand.clicked() {
                d.bands.insert("user".to_owned(), true);
                for g in &d.user_groups {
                    d.bands.insert(format!("user-group:{}", g.id), true);
                }
            }
            let collapse = ui_kit::button(ui, "Collapse all", ui_kit::Button::Small);
            if collapse.clicked() {
                for g in &d.user_groups {
                    d.bands.insert(format!("user-group:{}", g.id), false);
                }
            }
        }
        let summary = format!("{} parameters · {} formulas", sections.users.len(), formula_count);
        inline_dim(ui, &summary);
        let inspector = ui_kit::checkbox(ui, "Inspector", &mut d.workbench.show_inspector);
        crate::scenario::publish_handle("params:wb:inspector_toggle", inspector.rect.center());
        if inspector.changed() {
            d.forget_grids(ui.ctx());
        }
    });

    let show_drawer = d.workbench.show_inspector && !sections.users.is_empty();
    if show_drawer {
        // Bound the spreadsheet table height so the Bottom Inspector stays pinned inside the
        // dialog viewport without scrolling off-screen or triggering an outer scrollbar.
        let body_bottom = ui.clip_rect().bottom() - t.space_12;
        let narrow = avail < 520.0;
        let inspector_reserve = if narrow { 164.0 } else { 132.0 };
        let remaining = if body_bottom.is_finite() { (body_bottom - ui.cursor().top()).clamp(230.0, 900.0) } else { 390.0 };
        let table_h = (remaining - inspector_reserve).max(140.0);
        egui::ScrollArea::vertical().id_salt(("wb_studio_table", d.opening)).max_height(table_h).auto_shrink([false, false]).show(ui, |ui| {
            workbench_table(app, ui, d, sections, name_floor, all, None);
        });
        ui.add_space(t.space_6);
        inspector_drawer(app, ui, d, &sections.users);
    } else {
        workbench_table(app, ui, d, sections, name_floor, all, None);
    }
}

/// Concept B Collapsible Bottom Inspector Drawer: live value slider, full unwrapped formula,
/// upstream/downstream dependency trace, and editable Comment for the selected parameter.
fn inspector_drawer(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, rows: &[&Row]) {
    let Some(r) = d
        .workbench
        .inspected
        .as_deref()
        .and_then(|name| rows.iter().copied().find(|row| row.name == name))
        .or_else(|| d.redesign.selected.iter().find_map(|name| rows.iter().copied().find(|row| row.name == *name)))
        .or_else(|| rows.iter().copied().find(|row| row.source == "user"))
        .or_else(|| rows.first().copied())
        .cloned()
    else {
        return;
    };
    let t = Tokens::get();
    let kind = row_kind(&r);
    let group_tag = match r.user_group {
        Some(id) => d.user_groups.iter().find(|g| g.id == id).map(|g| {
            let path = d.group_paths.get(&id).map(String::as_str).unwrap_or(&g.name);
            if g.namespace { (format!("{path}.  Namespace"), true) } else { (path.to_owned(), false) }
        }),
        None if r.source == "user" => Some((tr("parameters.groups.default").to_owned(), false)),
        None if !r.group.is_empty() => Some((r.group.clone(), false)),
        None => None,
    };

    ui_kit::CardSurface(t).frame().outer_margin(egui::Margin::ZERO).inner_margin(egui::Margin::symmetric(t.space_10 as i8, t.space_6 as i8)).show(
        ui,
        |ui| {
            ui.set_min_width(ui.available_width());
            let _names = solidcraft_ui_text::resolved_labels();
            // Line 1: Identity + Kind badge + Group pill + live value / numeric slider
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = t.space_6;
                inline_dim(ui, "INSPECTOR");
                inline_strong(ui, &r.name);
                inline_tag(ui, kind_text(&r), matches!(kind, RowKind::Formula | RowKind::TextFormula | RowKind::Error));
                if let Some((label, is_ns)) = &group_tag {
                    inline_tag(ui, label, *is_ns);
                }
                let shown_val = show_value(&r);
                inline_dim(ui, "=");
                let val_rich = egui::RichText::new(&shown_val).font(egui::FontId::monospace(t.font_label)).color(if r.error.is_some() {
                    t.form_error
                } else {
                    t.form_ink
                });
                ui.add(egui::Label::new(val_rich).extend());

                // Live numeric scrubber for any direct numeric user parameter!
                if !r.read_only && !is_text_param(&r) && kind == RowKind::Literal {
                    let expr_now = d.editing.get(&r.name).cloned().unwrap_or_else(|| r.expression.clone());
                    let numeric_text = expr_now.trim().strip_suffix(&r.unit).unwrap_or(expr_now.trim()).trim();
                    if let Ok(mut value) = numeric_text.parse::<f64>()
                        && value.is_finite()
                    {
                        let extent = value.abs().max(10.0) * 2.0;
                        let slider_w = 140.0_f32.min((ui.available_width() - t.space_8).max(80.0));
                        ui.allocate_ui(egui::vec2(slider_w, t.control_height), |ui| {
                            let response = ui_kit::slider(
                                ui,
                                &mut value,
                                0.0..=extent,
                                ui_kit::Slider { format: |v| format!("{v:.2}"), show_value: false, ..Default::default() },
                            );
                            crate::scenario::publish_handle("params:wb:inspector_slider", response.rect.center());
                            if response.changed() {
                                let formatted = if r.unit.is_empty() { format!("{value:.2}") } else { format!("{value:.2} {}", r.unit) };
                                d.editing.insert(r.name.clone(), formatted.clone());
                                if response.drag_stopped() || response.clicked() || !ui.input(|i| i.pointer.any_down()) {
                                    d.error = app.run("parameters.change", json!({"name": r.name, "expression": formatted})).err();
                                }
                            }
                        });
                    }
                }
            });

            ui.add_space(t.space_4);

            // Line 2: Full unwrapped expression + upstream Reads -> downstream Used by
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = t.space_6;
                inline_dim(ui, "Expression:");
                let expr_rich = egui::RichText::new(&r.expression).font(egui::FontId::monospace(t.font_small)).color(t.form_ink);
                ui.add(egui::Label::new(expr_rich).extend());

                let reads: Vec<String> =
                    if is_text_param(&r) { solidcraft_engine::doc::text_params::references(&r.expression) } else { expr::references(&r.expression) };
                if !reads.is_empty() {
                    inline_dim(ui, "·  Reads:");
                    inline_tag(ui, &reads.join(", "), true);
                }
                inline_dim(ui, "·  Used by:");
                if r.readers.is_empty() {
                    inline_dim(ui, "none (unused)");
                } else {
                    inline_tag(ui, &r.readers.join(", "), false);
                }
            });

            // Line 3: Compact inline Comment editor
            ui.add_space(t.space_4);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.space_6;
                inline_dim(ui, "Comment:");
                let mut comment = d.comments.get(&r.name).cloned().unwrap_or_else(|| r.comment.clone());
                let id = ui.make_persistent_id(("wb_inspector_comment", &r.name));
                let response = ui_kit::cell_editor(ui, id, &mut comment, "Add a note for this parameter…", false);
                if response.changed() {
                    d.comments.insert(r.name.clone(), comment.clone());
                }
                if response.lost_focus() && comment != r.comment {
                    d.error = app.run("parameters.comment", json!({"name": r.name, "comment": comment})).err();
                }
            });
        },
    );
}

/// Compute subtree counts per group id (direct + all descendants).
fn subtree_counts(d: &ParamsDialog, sections: &Sections<'_>) -> (usize, usize, BTreeMap<u64, usize>, usize) {
    let mut default_count = 0usize;
    let mut named_dims = 0usize;
    let mut direct: BTreeMap<u64, usize> = BTreeMap::new();
    for row in &sections.users {
        if row.source != "user" {
            named_dims += 1;
        } else if let Some(id) = row.user_group {
            *direct.entry(id).or_default() += 1;
        } else {
            default_count += 1;
        }
    }
    let mut totals = direct.clone();
    // `d.user_groups` is in parent-before-child tree order; walking in reverse rolls counts up cleanly.
    for group in d.user_groups.iter().rev() {
        if let Some(parent) = group.parent {
            let count = totals.get(&group.id).copied().unwrap_or(0);
            *totals.entry(parent).or_default() += count;
        }
    }
    (sections.users.len(), default_count, totals, named_dims)
}

fn descendants_of(groups: &[solidcraft_engine::doc::UserParameterGroup], root: u64) -> HashSet<u64> {
    let mut set = HashSet::from([root]);
    for group in groups {
        if group.parent.is_some_and(|p| set.contains(&p)) {
            set.insert(group.id);
        }
    }
    set
}

fn group_tree_sidebar(ui: &mut egui::Ui, d: &mut ParamsDialog, sections: &Sections<'_>) {
    let t = Tokens::get();
    let (all_count, default_count, totals, named_dims) = subtree_counts(d, sections);
    let children_set: HashSet<u64> = d.user_groups.iter().filter_map(|g| g.parent).collect();
    let groups_snapshot = d.user_groups.clone();
    let paths_snapshot = d.group_paths.clone();
    let active_scope = d.workbench.scope;

    let doc_scope = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(d.listed.as_ref().map_or("", |((id, _), _)| id.as_str()), &mut h);
        std::hash::Hasher::finish(&h)
    };

    // Depth lookup in one linear pass (groups are parent-before-child).
    let mut depths: BTreeMap<u64, usize> = BTreeMap::new();
    for group in &groups_snapshot {
        let depth = group.parent.and_then(|p| depths.get(&p)).map_or(0, |p| p + 1);
        depths.insert(group.id, depth);
    }

    let group_by_id: BTreeMap<u64, solidcraft_engine::doc::UserParameterGroup> = groups_snapshot.iter().map(|g| (g.id, g.clone())).collect();
    let accept_groups = |dragged: &Dragged, target: NodeId, zone: Zone| -> bool {
        if dragged.class != GROUP_DRAG_CLASS || zone != Zone::Into {
            return false;
        }
        let Some(&drag_node) = dragged.ids.first() else { return false };
        let Some(drag_id) = drag_node.checked_sub(NODE_GROUP_BASE) else { return false };
        let Some(src) = group_by_id.get(&drag_id) else { return false };
        if target == NODE_ALL {
            return src.parent.is_some();
        }
        let Some(target_id) = target.checked_sub(NODE_GROUP_BASE) else { return false };
        let Some(dst) = group_by_id.get(&target_id) else { return false };
        if src.namespace != dst.namespace || src.id == dst.id || src.parent == Some(dst.id) {
            return false;
        }
        !descendants_of(&groups_snapshot, src.id).contains(&dst.id)
    };

    let mut events = Vec::new();
    let mut drawn_nodes = Vec::new();
    ui_kit::CardSurface(t)
        .frame()
        .outer_margin(egui::Margin { left: t.space_12 as i8, right: 0, top: t.space_8 as i8, bottom: t.space_12 as i8 })
        .inner_margin(egui::Margin::same(t.space_6 as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // Sidebar header: title + Expand/Collapse all
            ui.horizontal(|ui| {
                inline_strong(ui, "Groups");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = t.space_2;
                    if !children_set.is_empty() {
                        let collapse = ui_kit::compact_button(ui, "−", "Collapse all subgroups", true, false);
                        if collapse.clicked() {
                            for &id in &children_set {
                                d.workbench.tree_folds.set_open(&format!("g:{id}"), true, false);
                            }
                        }
                        let expand = ui_kit::compact_button(ui, "+", "Expand all subgroups", true, false);
                        if expand.clicked() {
                            for &id in &children_set {
                                d.workbench.tree_folds.set_open(&format!("g:{id}"), true, true);
                            }
                        }
                    }
                });
            });
            ui_kit::divider(ui, "wb_sidebar_top");

            let _names = solidcraft_ui_text::resolved_labels();
            let output = Browser::new(&mut d.workbench.browser, Style { compact: true, eye_left: false }, doc_scope)
                .keyboard(true)
                .scroll(false)
                .accept(&accept_groups)
                .show(ui, |rows| {
                    let all_count_text = all_count.to_string();
                    rows.row(Node {
                        id: NODE_ALL,
                        key: "params:wb:scope:all",
                        row: ui_kit::Row {
                            icon: "list",
                            label: "All Parameters",
                            handle: Some("params:wb:scope:all"),
                            name: true,
                            selected: active_scope == Scope::All,
                            count: &all_count_text,
                            tip: Some("Show all groups and parameters (drop a subgroup here to move it to root)"),
                            ..Default::default()
                        },
                        select: Selectable::Yes(0),
                        drops: Drops { before: false, into: true },
                        ..Default::default()
                    });

                    let default_text = default_count.to_string();
                    rows.row(Node {
                        id: NODE_DEFAULT,
                        key: "params:wb:scope:default",
                        row: ui_kit::Row {
                            icon: "folder",
                            label: tr("parameters.groups.default"),
                            handle: Some("params:wb:scope:default"),
                            name: true,
                            selected: active_scope == Scope::Default,
                            count: &default_text,
                            tip: Some("Unassigned user parameters"),
                            ..Default::default()
                        },
                        select: Selectable::Yes(0),
                        ..Default::default()
                    });

                    let mut closed_depth: Option<usize> = None;
                    for group in &groups_snapshot {
                        let depth = depths.get(&group.id).copied().unwrap_or(0);
                        if closed_depth.is_some_and(|d_closed| depth > d_closed) {
                            continue;
                        }
                        let has_kids = children_set.contains(&group.id);
                        let fold_key = format!("g:{}", group.id);
                        let is_open = !has_kids || d.workbench.tree_folds.is_open(&fold_key, true);
                        closed_depth = (!is_open).then_some(depth);

                        let label = if group.namespace { format!("{}.", group.name) } else { group.name.clone() };
                        let count_text = totals.get(&group.id).copied().unwrap_or(0).to_string();
                        let key = format!("params:wb:scope:group:{}", group.id);
                        let secondary = if group.namespace { "ns" } else { "" };
                        let full_path = paths_snapshot.get(&group.id).map(String::as_str).unwrap_or(&group.name);
                        let tip = if group.namespace {
                            format!("Namespace `{full_path}.` — click to scope, F2 to rename, drag to move")
                        } else {
                            format!("Folder `{full_path}` — click to scope, F2 to rename, drag to move")
                        };

                        let gid = group.id;
                        let gname = group.name.clone();
                        let gparent = group.parent;
                        let gns = group.namespace;
                        let groups_for_menu = groups_snapshot.clone();
                        let paths_for_menu = paths_snapshot.clone();
                        let menu_builder = move || build_group_context_items(gid, &gname, gparent, gns, &groups_for_menu, &paths_for_menu);

                        rows.row(Node {
                            id: NODE_GROUP_BASE + group.id,
                            key: &key,
                            name: Some(&group.name),
                            row: ui_kit::Row {
                                depth,
                                fold: has_kids.then_some(is_open),
                                icon: "folder",
                                label: &label,
                                handle: Some(&key),
                                name: true,
                                rename: true,
                                selected: active_scope == Scope::Group(group.id),
                                secondary,
                                count: &count_text,
                                tip: Some(&tip),
                                colour_bar: group.namespace.then_some(t.form_primary),
                                ..Default::default()
                            },
                            select: Selectable::Yes(GROUP_DRAG_CLASS),
                            rename: Rename::Inline,
                            drag: Some(GROUP_DRAG_CLASS),
                            drops: Drops { before: false, into: true },
                            menu: NodeMenu::Items(&menu_builder),
                            ..Default::default()
                        });
                    }

                    if named_dims > 0 {
                        let dim_text = named_dims.to_string();
                        rows.row(Node {
                            id: NODE_NAMED_DIMS,
                            key: "params:wb:scope:dimensions",
                            row: ui_kit::Row {
                                icon: "dimension",
                                label: tr("parameters.groups.dimensions"),
                                handle: Some("params:wb:scope:dimensions"),
                                name: true,
                                selected: active_scope == Scope::NamedDimensions,
                                count: &dim_text,
                                tip: Some("Model dimensions given custom names"),
                                ..Default::default()
                            },
                            select: Selectable::Yes(0),
                            ..Default::default()
                        });
                    }
                });
            events = output.events;
            drawn_nodes = output.drawn;
            ui_kit::divider(ui, "wb_sidebar_bottom");
            let create = ui_kit::icon_label_button(ui, tr!("cmd.parameters.group.create"), "plus", true, false);
            crate::scenario::publish_handle("params:user-group:create", create.rect.center());
            if create.clicked() {
                d.error = None;
                d.group_name = Some(redesign::new_group_draft(None, false));
            }
        });

    for drawn in drawn_nodes {
        crate::scenario::publish_handle(&drawn.key, drawn.rect.center());
    }
    handle_tree_events(d, &groups_snapshot, events);
}

fn build_group_context_items(
    id: u64,
    name: &str,
    parent: Option<u64>,
    namespace: bool,
    groups: &[solidcraft_engine::doc::UserParameterGroup],
    paths: &BTreeMap<u64, String>,
) -> Vec<ui_kit::Item> {
    let excluded = descendants_of(groups, id);
    let destination = |target_parent: Option<u64>, label: &str| {
        let mut item = ui_kit::Item::action(&format!("parent:{}", target_parent.unwrap_or_default()), label, "folder");
        item.params = Some(json!({"group": id, "name": name, "parent": target_parent}));
        item.on_if(target_parent != parent)
    };
    let mut places = vec![destination(None, tr("parameters.hierarchy.root"))];
    for g in groups {
        if !excluded.contains(&g.id)
            && g.namespace == namespace
            && let Some(path) = paths.get(&g.id)
        {
            places.push(destination(Some(g.id), path));
        }
    }
    vec![
        ui_kit::Item::action("child", tr("parameters.hierarchy.child"), "folder"),
        ui_kit::Item::action("rename", tr("cmd.parameters.group.rename"), "rename"),
        ui_kit::Item::submenu("parent", tr("parameters.hierarchy.move"), "folder", places),
        ui_kit::Item::action("delete", tr("cmd.parameters.group.delete"), "delete"),
    ]
}

fn handle_tree_events(d: &mut ParamsDialog, groups: &[solidcraft_engine::doc::UserParameterGroup], events: Vec<BrowserEvent>) {
    for event in events {
        match event {
            BrowserEvent::Select { id, .. } | BrowserEvent::Click(id) | BrowserEvent::Open(id) => {
                let next = match id {
                    NODE_ALL => Scope::All,
                    NODE_DEFAULT => Scope::Default,
                    NODE_NAMED_DIMS => Scope::NamedDimensions,
                    other => other.checked_sub(NODE_GROUP_BASE).map_or(Scope::All, Scope::Group),
                };
                if d.workbench.scope != next {
                    d.workbench.scope = next;
                    d.reset_scroll = true;
                }
            }
            BrowserEvent::Fold { id, open } => {
                if let Some(gid) = id.checked_sub(NODE_GROUP_BASE) {
                    d.workbench.tree_folds.set_open(&format!("g:{gid}"), true, open);
                }
            }
            BrowserEvent::Rename { id, text } => {
                if let Some(gid) = id.checked_sub(NODE_GROUP_BASE)
                    && let Some(group) = groups.iter().find(|g| g.id == gid)
                {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() && trimmed != group.name {
                        d.group_action = Some(("parameters.group.rename", json!({"group": gid, "name": trimmed})));
                    }
                }
            }
            BrowserEvent::Move { ids, target, zone: Zone::Into, .. } => {
                if let Some(&drag_node) = ids.first()
                    && let Some(gid) = drag_node.checked_sub(NODE_GROUP_BASE)
                    && let Some(group) = groups.iter().find(|g| g.id == gid)
                {
                    let new_parent = if target == NODE_ALL { None } else { target.checked_sub(NODE_GROUP_BASE) };
                    if new_parent != group.parent {
                        d.group_action = Some(("parameters.group.rename", json!({"group": gid, "name": group.name, "parent": new_parent})));
                    }
                }
            }
            BrowserEvent::Action { id, action, params } => {
                if let Some(gid) = id.checked_sub(NODE_GROUP_BASE)
                    && let Some(group) = groups.iter().find(|g| g.id == gid)
                {
                    match action.as_str() {
                        "rename" => {
                            d.error = None;
                            d.workbench.browser.start_rename(id, &group.name);
                        }
                        "child" => {
                            d.error = None;
                            d.group_name = Some(redesign::new_group_draft(Some(gid), group.namespace));
                        }
                        "delete" => {
                            d.group_action = Some(("parameters.group.delete", json!({"group": gid})));
                        }
                        key if key.starts_with("parent:") => {
                            if let Some(params) = params {
                                d.group_action = Some(("parameters.group.rename", params));
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

fn inline_strong(ui: &mut egui::Ui, text: &str) {
    let t = Tokens::get();
    let rich = egui::RichText::new(text).font(egui::FontId::proportional(t.font_heading)).strong().color(t.form_ink);
    ui.add(egui::Label::new(rich).extend());
}

fn inline_dim(ui: &mut egui::Ui, text: &str) {
    let t = Tokens::get();
    let rich = egui::RichText::new(text).font(egui::FontId::proportional(t.font_small)).color(t.form_dim);
    ui.add(egui::Label::new(rich).extend());
}

fn inline_tag(ui: &mut egui::Ui, text: &str, accent: bool) {
    let t = Tokens::get();
    let ink = if accent { t.form_primary } else { t.form_dim };
    let fill = if accent { t.selected_bg } else { t.control_fill };
    let font = egui::FontId::proportional(t.font_small);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let size = galley.size() + egui::vec2(t.space_10, t.space_4);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, t.radius_sm, fill);
        let pos = egui::pos2(rect.left() + t.space_6.min(t.space_4 + 1.0), rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(pos, galley, ink);
    }
}

/// Scope breadcrumb + contextual instant "+ Add parameter" strip sitting flush above the table card.
fn scope_header_bar(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, sections: &Sections<'_>, width: f32) {
    let t = Tokens::get();
    ui.add_space(t.space_8);
    let inner_w = (width - t.space_12 * 2.0).max(200.0);
    ui.horizontal(|ui| {
        ui.add_space(t.space_12);
        ui.allocate_ui_with_layout(egui::vec2(inner_w, t.control_height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = t.space_6;
            let _names = solidcraft_ui_text::resolved_labels();
            match d.workbench.scope {
                Scope::All => {
                    inline_strong(ui, "All Parameters");
                    inline_dim(ui, &format!("({})", sections.users.len()));
                }
                Scope::Default => {
                    if ui_kit::text_button(ui, "All", true).clicked() {
                        d.workbench.scope = Scope::All;
                    }
                    inline_dim(ui, "›");
                    inline_strong(ui, tr("parameters.groups.default"));
                }
                Scope::NamedDimensions => {
                    if ui_kit::text_button(ui, "All", true).clicked() {
                        d.workbench.scope = Scope::All;
                    }
                    inline_dim(ui, "›");
                    inline_strong(ui, tr("parameters.groups.dimensions"));
                }
                Scope::Group(id) => {
                    if ui_kit::text_button(ui, "All", true).clicked() {
                        d.workbench.scope = Scope::All;
                    }
                    let chain = ancestor_chain(&d.user_groups, id);
                    let last_idx = chain.len().saturating_sub(1);
                    for (i, group) in chain.iter().enumerate() {
                        inline_dim(ui, "›");
                        let label = if group.namespace { format!("{}.", group.name) } else { group.name.clone() };
                        if i == last_idx {
                            inline_strong(ui, &label);
                            inline_tag(ui, if group.namespace { "Namespace" } else { "Folder" }, group.namespace);
                        } else if ui_kit::text_button(ui, &label, true).clicked() {
                            d.workbench.scope = Scope::Group(group.id);
                        }
                    }
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = t.space_6;
                if let Scope::Group(id) = d.workbench.scope {
                    let add = ui_kit::icon_label_button(ui, tr!("ui.add_parameter"), "plus", true, false);
                    crate::scenario::publish_handle("params:wb:add_scoped", add.rect.center());
                    if add.clicked() {
                        quick_add_parameter(app, d, Some(id));
                    }
                    if d.user_groups.iter().any(|g| g.parent == Some(id)) {
                        let _ = ui_kit::checkbox(ui, "Subgroups", &mut d.workbench.include_subgroups);
                    }
                } else if matches!(d.workbench.scope, Scope::All | Scope::Default) {
                    let add = ui_kit::icon_label_button(ui, tr!("ui.add_parameter"), "plus", true, false);
                    crate::scenario::publish_handle("params:wb:add_scoped", add.rect.center());
                    if add.clicked() {
                        quick_add_parameter(app, d, None);
                    }
                }
            });
        });
    });
}

fn ancestor_chain(groups: &[solidcraft_engine::doc::UserParameterGroup], id: u64) -> Vec<solidcraft_engine::doc::UserParameterGroup> {
    let by_id: BTreeMap<_, _> = groups.iter().map(|g| (g.id, g)).collect();
    let mut chain = Vec::new();
    let mut current = Some(id);
    for _ in 0..8 {
        let Some(gid) = current else { break };
        let Some(&group) = by_id.get(&gid) else { break };
        chain.push(group.clone());
        current = group.parent;
    }
    chain.reverse();
    chain
}

/// Compact scope dropdown bar + New Group / Add Parameter shown when narrow (< 640 pt), tree hidden, or Live Tuner Deck.
fn narrow_scope_strip(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, sections: &Sections<'_>) {
    let t = Tokens::get();
    let compact_bar = ui.available_width() < 460.0;
    let (all_count, default_count, totals, named_dims) = subtree_counts(d, sections);
    let label = match d.workbench.scope {
        Scope::All => {
            if compact_bar {
                format!("All ({all_count}) ▾")
            } else {
                format!("Scope: All ({all_count})")
            }
        }
        Scope::Default => {
            if compact_bar {
                format!("Default ({default_count}) ▾")
            } else {
                format!("Scope: {} ({default_count})", tr("parameters.groups.default"))
            }
        }
        Scope::NamedDimensions => {
            if compact_bar {
                format!("Dims ({named_dims}) ▾")
            } else {
                format!("Scope: {} ({named_dims})", tr("parameters.groups.dimensions"))
            }
        }
        Scope::Group(id) => {
            let path = d.group_paths.get(&id).map(String::as_str).unwrap_or("Group");
            let count = totals.get(&id).copied().unwrap_or(0);
            if compact_bar { format!("{path} ({count}) ▾") } else { format!("Scope: {path} ({count})") }
        }
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_6;
        let _names = solidcraft_ui_text::resolved_labels();
        let button = ui_kit::icon_label_button(ui, &label, "folder", true, false);
        crate::scenario::publish_handle("params:wb:scope_picker", button.rect.center());
        let mut items = vec![
            ui_kit::Item::action("scope:all", &format!("All Parameters ({all_count})"), "list"),
            ui_kit::Item::action("scope:default", &format!("{} ({default_count})", tr("parameters.groups.default")), "folder"),
        ];
        for g in &d.user_groups {
            let path = d.group_paths.get(&g.id).map(String::as_str).unwrap_or(&g.name);
            let shown = if g.namespace {
                format!("{path}. ({})", totals.get(&g.id).copied().unwrap_or(0))
            } else {
                format!("{path} ({})", totals.get(&g.id).copied().unwrap_or(0))
            };
            items.push(ui_kit::Item::action(&format!("scope:group:{}", g.id), &shown, "folder"));
        }
        if named_dims > 0 {
            items.push(ui_kit::Item::action("scope:dims", &format!("{} ({named_dims})", tr("parameters.groups.dimensions")), "dimension"));
        }
        if let Some(picked) = ui_kit::Menu::button_items(&button, &items) {
            d.workbench.scope = match picked.id.as_str() {
                "scope:all" => Scope::All,
                "scope:default" => Scope::Default,
                "scope:dims" => Scope::NamedDimensions,
                other => other.strip_prefix("scope:group:").and_then(|s| s.parse().ok()).map_or(Scope::All, Scope::Group),
            };
            d.reset_scroll = true;
        }
        let group_label = if compact_bar { "Group" } else { tr!("cmd.parameters.group.create") };
        let create = ui_kit::icon_label_button(ui, group_label, "folder", true, false).backing_on_hover_text(tr!("cmd.parameters.group.create"));
        crate::scenario::publish_handle("params:user-group:create", create.rect.center());
        if create.clicked() {
            d.error = None;
            d.group_name = Some(redesign::new_group_draft(None, false));
        }
        if !matches!(d.workbench.scope, Scope::NamedDimensions) {
            let target = match d.workbench.scope {
                Scope::Group(id) => Some(id),
                _ => None,
            };
            let add_label = if compact_bar { "Param" } else { tr!("ui.add_parameter") };
            let add = ui_kit::icon_label_button(ui, add_label, "plus", true, false).backing_on_hover_text(tr!("ui.add_parameter"));
            crate::scenario::publish_handle("params:wb:add_scoped", add.rect.center());
            if add.clicked() {
                quick_add_parameter(app, d, target);
            }
        }
    });
}

fn scoped_bands<'a>(d: &ParamsDialog, sections: &Sections<'a>) -> Vec<NamedBand<'a>> {
    let mut bands = visible_bands(d, sections);
    match d.workbench.scope {
        Scope::All => bands,
        Scope::Default => {
            bands.retain(|b| b.key == "user");
            bands
        }
        Scope::NamedDimensions => {
            bands.retain(|b| b.key == "named-dimensions");
            bands
        }
        Scope::Group(id) => {
            let allowed: HashSet<u64> = if d.workbench.include_subgroups { descendants_of(&d.user_groups, id) } else { HashSet::from([id]) };
            let base_depth = bands.iter().find(|b| group_id(&b.key) == Some(id)).map_or(0, |b| b.depth);
            bands.retain(|b| group_id(&b.key).is_some_and(|gid| allowed.contains(&gid)));
            for band in &mut bands {
                band.depth = band.depth.saturating_sub(base_depth);
            }
            bands
        }
    }
}

/// Shared frozen-column table renderer for Concept A (reuses `band_at`, `ParamGrid`, `Grid`,
/// and `SelectionBar` + bulk group move).
fn workbench_table<'a>(
    app: &mut SolveApp,
    ui: &mut egui::Ui,
    d: &mut ParamsDialog,
    sections: &Sections<'a>,
    name_floor: f32,
    all: &[Row],
    scoped: Option<Vec<NamedBand<'a>>>,
) {
    let t = Tokens::get();
    let units: Vec<_> = UNITS.iter().map(|unit| unit_label(unit)).collect();
    let unit_width = ui_kit::ContentWidth::dropdown(ui, &units).max(t.space_24 * 3.0 + t.space_6);
    let avail_table = ui.available_width();
    d.redesign.narrow = avail_table < 520.0;
    // In Concept B (or expanded Concept D) with the Bottom Inspector open, comments live
    // full-width in the inspector, giving formulas extra room unless the window is very wide.
    let inspector_active = (d.workbench.layout == LayoutStyle::SpreadsheetStudio
        || (d.workbench.layout == LayoutStyle::LiveTuner && d.workbench.tuner_expanded))
        && d.workbench.show_inspector;
    let wide_threshold = if inspector_active { 980.0 } else { 740.0 };
    d.workbench.wide_table = avail_table >= wide_threshold;
    let cols = redesign::column_order(d);
    let columns = redesign::columns(name_floor, unit_width, cols);
    let column_state =
        columns_id().with((d.redesign.view == redesign::View::Dimensions, d.redesign.narrow, d.workbench.wide_table || d.workbench.show_comment));
    let manual: Vec<Option<f32>> = ui.ctx().data_mut(|m| m.get_persisted(column_state)).unwrap_or_default();
    // Freeze leading Star/Kind/Name on the left and trailing Actions on the right when space allows.
    let layout: Vec<_> = columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let col_id = cols.get(i).copied().unwrap_or(usize::MAX);
            let mut col = c.layout(manual.get(i).copied().flatten());
            if matches!(col_id, STAR | KIND | NAME) && d.redesign.view != redesign::View::Dimensions {
                col = col.frozen();
            } else if col_id == ACTIONS {
                col = col.frozen_right();
            }
            col
        })
        .collect();

    ui_kit::table_custom(ui, "parameters", &layout, tr!("manage.empty"), |ui, table| {
        if d.workbench.compact {
            table.compact();
        }
        redesign::bulk(app, ui, d, all);
        bulk_move_to_group(app, ui, d, all);
        table.headers_resizable(ui, column_state, |ui, index| {
            if cols.get(index) != Some(&NAME) {
                return false;
            }
            let response = ui_kit::sort_header(ui, "Name", &mut d.sort);
            for salt in ["fav", "user"].into_iter().chain(sections.groups.iter().map(|(group, _)| *group)) {
                crate::scenario::publish_handle(&format!("params:sort:{salt}"), response.rect.center());
            }
            true
        });
        if d.redesign.view == redesign::View::Favorites {
            table.emphasize_groups();
            band(app, ui, table, d, ("fav", tr!("parameters.redesign.key"), &sections.favorites), &columns);
        } else if d.redesign.view == redesign::View::Groups {
            table.emphasize_groups();
            let bands = scoped.unwrap_or_else(|| visible_bands(d, sections));
            for section in bands {
                band_at(app, ui, table, d, (&section.key, &section.label, &section.rows), &columns, section.depth);
            }
        } else {
            let order = {
                let components: Vec<_> = app.session.doc.components.iter().map(|c| (c.id, c.parent, c.name.as_str())).collect();
                let of_group: Vec<u64> = sections.groups.iter().map(|(_, m)| m.first().map_or(0, |r| r.component)).collect();
                listing_order(&of_group, &components, app.preferences.params_group_by_component)
            };
            draw_entries(app, ui, table, d, (&order, &sections.groups), &columns, 0);
        }
    });

    let viewport = crate::scenario::rect_of("dialog:table:parameters:viewport");
    let content_width = crate::scenario::count_of("dialog:table:parameters:content_width");
    for salt in ["fav", "user"].into_iter().chain(sections.groups.iter().map(|(group, _)| *group)) {
        if let Some(rect) = viewport {
            crate::scenario::publish_rect(&format!("dialog:table:{salt}:viewport"), rect);
        }
        if let Some(width) = content_width {
            crate::scenario::publish_count(&format!("dialog:table:{salt}:content_width"), width);
        }
    }
}

/// Bulk "Move to group..." menu right beneath SelectionBar when >= 2 user parameters are selected.
fn bulk_move_to_group(app: &mut SolveApp, ui: &mut egui::Ui, d: &mut ParamsDialog, all: &[Row]) {
    if d.redesign.selected.len() < 2 || d.user_groups.is_empty() {
        return;
    }
    let selected: Vec<&Row> = all.iter().filter(|r| d.redesign.selected.contains(&r.name)).collect();
    if selected.len() < 2 || !selected.iter().all(|r| r.source == "user") {
        return;
    }
    let _names = solidcraft_ui_text::resolved_labels();
    let button = ui_kit::icon_label_button(ui, "Move selected to group…", "folder", true, false);
    crate::scenario::publish_handle("params:wb:bulk_move", button.rect.center());
    let mut items = vec![ui_kit::Item::action("bulk:default", tr("parameters.groups.default"), "folder")];
    for group in &d.user_groups {
        let path = d.group_paths.get(&group.id).map(String::as_str).unwrap_or(&group.name);
        let label = if group.namespace { format!("{path}.") } else { path.to_owned() };
        items.push(ui_kit::Item::action(&format!("bulk:group:{}", group.id), &label, "folder"));
    }
    if let Some(picked) = ui_kit::Menu::button_items(&button, &items) {
        let mut steps: Vec<(&'static str, Value)> = Vec::new();
        let mut renames: Vec<(String, String)> = Vec::new();
        if picked.id == "bulk:default" {
            for r in &selected {
                if let Some((_, leaf)) = r.name.rsplit_once('.') {
                    steps.push(("parameters.rename", json!({"name": r.name, "new_name": leaf})));
                    renames.push((r.name.clone(), leaf.to_owned()));
                } else {
                    steps.push(("parameters.group.assign", json!({"name": r.name, "group": null})));
                }
            }
        } else if let Some(gid) = picked.id.strip_prefix("bulk:group:").and_then(|s| s.parse::<u64>().ok())
            && let Some(group) = d.user_groups.iter().find(|g| g.id == gid)
        {
            if group.namespace
                && let Some(path) = d.group_paths.get(&gid)
            {
                for r in &selected {
                    let leaf = r.name.rsplit_once('.').map_or(r.name.as_str(), |(_, l)| l);
                    let new_name = format!("{path}.{leaf}");
                    if new_name != r.name {
                        steps.push(("parameters.rename", json!({"name": r.name, "new_name": new_name})));
                        renames.push((r.name.clone(), new_name));
                    }
                }
            } else {
                for r in &selected {
                    if r.name.contains('.') {
                        let leaf = r.name.rsplit_once('.').map_or(r.name.as_str(), |(_, l)| l);
                        steps.push(("parameters.rename", json!({"name": r.name, "new_name": leaf})));
                        steps.push(("parameters.group.assign", json!({"name": leaf, "group": gid})));
                        renames.push((r.name.clone(), leaf.to_owned()));
                    } else {
                        steps.push(("parameters.group.assign", json!({"name": r.name, "group": gid})));
                    }
                }
            }
        }
        if !steps.is_empty() {
            d.error = app.run_as_one(&steps).err();
            if d.error.is_none() {
                for (old, new) in renames {
                    redesign::renamed(app, d, &old, &new);
                }
            }
        }
    }
}
