use crate::design::FadeText;
use beale_contracts::workspace_mode::WorkspaceMode;
use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, Tx, col, el, icon, row, text, text_input};

use crate::{
    FormSpec, SelectionMenu, State, ThemeStyle, ViewLocation, form_button,
    form_controls::icon_action_button,
    form_item_row, form_label_font,
    icons::{FOLDER_OPEN, PEN, PLUS},
    modal_dialog, selection_button, settings_form, settings_form_card, settings_form_with_action,
    toggle_selection_menu, ui_font, view_title_font,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum CreationTab {
    #[default]
    Import,
    Foundation,
    Surfaces,
    Rules,
}

struct TabSpec {
    tab: CreationTab,
    key: &'static str,
    label: &'static str,
}

/// Narrowest label column beside a form control before the control wraps below it.
const ROW_LABEL_MIN_WIDTH: f32 = 200.0;

const TABS: [TabSpec; 4] = [
    TabSpec {
        tab: CreationTab::Import,
        key: "workspace-tab-import",
        label: "Import",
    },
    TabSpec {
        tab: CreationTab::Foundation,
        key: "workspace-tab-foundation",
        label: "General",
    },
    TabSpec {
        tab: CreationTab::Surfaces,
        key: "workspace-tab-surfaces",
        label: "Surfaces",
    },
    TabSpec {
        tab: CreationTab::Rules,
        key: "workspace-tab-rules",
        label: "Rules",
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BasicEdit {
    Name,
    Directory,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ImportSource {
    #[default]
    None,
    LocalDirectory,
    ResearchKit,
    CustomInstructions,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ResearchKit {
    #[default]
    HackerOne,
    Bugcrowd,
}

impl ResearchKit {
    pub(crate) const ALL: [Self; 2] = [Self::HackerOne, Self::Bugcrowd];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::HackerOne => "hackerone",
            Self::Bugcrowd => "bugcrowd",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::HackerOne => "HackerOne",
            Self::Bugcrowd => "Bugcrowd",
        }
    }

    pub(crate) fn enabled(self, state: &State) -> bool {
        match self {
            Self::HackerOne => state.research_kit_enabled,
            Self::Bugcrowd => state.bugcrowd_kit_enabled,
        }
    }
}

impl ImportSource {
    const ALL: [Self; 4] = [
        Self::None,
        Self::LocalDirectory,
        Self::ResearchKit,
        Self::CustomInstructions,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::LocalDirectory => "Local Directory",
            Self::ResearchKit => "Research Kit",
            Self::CustomInstructions => "Custom Instructions",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::None => "Configure workspace details manually.",
            Self::LocalDirectory => {
                "Re-add an existing Beale workspace without changing its files."
            }
            Self::ResearchKit => "Prepare surfaces and rules from a Research Kit.",
            Self::CustomInstructions => {
                "Prepare a draft from your instructions with the default large model."
            }
        }
    }
}

fn home_directory() -> Option<std::path::PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub(crate) fn display_directory(value: &str) -> String {
    let path = std::path::Path::new(value);
    if let Some(home) = home_directory() {
        if let Ok(relative) = path.strip_prefix(&home) {
            let suffix = relative.to_string_lossy().replace('\\', "/");
            return if suffix.is_empty() {
                "~/".to_owned()
            } else {
                format!("~/{suffix}")
            };
        }
        if cfg!(windows) {
            let path = value.replace('\\', "/");
            let home = home.to_string_lossy().replace('\\', "/");
            let path = path.strip_prefix("//?/").unwrap_or(&path);
            let home = home.strip_prefix("//?/").unwrap_or(&home);
            if let Some(prefix) = path.get(..home.len())
                && prefix.eq_ignore_ascii_case(home)
                && let Some(suffix) = path.get(home.len()..)
                && (suffix.is_empty() || suffix.starts_with('/'))
            {
                let suffix = suffix.trim_start_matches('/');
                return if suffix.is_empty() {
                    "~/".to_owned()
                } else {
                    format!("~/{suffix}")
                };
            }
        }
    }
    value.to_owned()
}

pub(crate) fn value_with_actions(
    key: &'static str,
    value: String,
    width: f32,
    actions: Vec<El>,
    theme: ThemeStyle<'_>,
) -> El {
    let empty = value.trim().is_empty();
    // Hug the value up to `width`: it sits at the row's end beside its label and at the start
    // of its own line when the row wraps.
    let mut control = row()
        .key(key)
        .max_w(width)
        .min_w(0.0)
        .h(32.0)
        .center_y()
        .gap(6.0)
        .child(
            text(if empty { "Required".to_owned() } else { value })
                .key(format!("{key}-value"))
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(14.0, 400.0))
                .color(theme.color(if empty { "#dca15f" } else { "#e2e2e2" })),
        );
    for action in actions {
        control = control.child(action);
    }
    control
}

impl CreationTab {
    pub(crate) fn label(self) -> &'static str {
        TABS.iter()
            .find(|spec| spec.tab == self)
            .expect("creation tab is defined")
            .label
    }

    fn index(self) -> usize {
        TABS.iter()
            .position(|spec| spec.tab == self)
            .expect("creation tab is defined")
    }

    pub(crate) fn next(self, surfaces_enabled: bool) -> Option<Self> {
        TABS.iter()
            .skip(self.index() + 1)
            .find(|spec| surfaces_enabled || spec.tab != Self::Surfaces)
            .map(|spec| spec.tab)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SurfaceKind {
    #[default]
    Repository,
    Documentation,
    Binary,
    Service,
    Domain,
    Other,
}

impl SurfaceKind {
    pub(crate) const ALL: [Self; 6] = [
        Self::Repository,
        Self::Documentation,
        Self::Binary,
        Self::Service,
        Self::Domain,
        Self::Other,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Repository => "repo",
            Self::Documentation => "documentation",
            Self::Binary => "binary",
            Self::Service => "service",
            Self::Domain => "domain",
            Self::Other => "other",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Repository => "Repository",
            Self::Documentation => "Documentation",
            Self::Binary => "Binary",
            Self::Service => "Service",
            Self::Domain => "Domain",
            Self::Other => "Other",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SurfaceScope {
    InScope,
    OutOfScope,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SurfaceCreator {
    User,
    // Agent-created surfaces will be supplied by later app-server session operations.
    #[allow(dead_code)]
    Agent,
}

impl SurfaceCreator {
    fn label(self) -> &'static str {
        match self {
            Self::User => "User",
            Self::Agent => "Agent",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Surface {
    pub(crate) kind: SurfaceKind,
    pub(crate) scope: SurfaceScope,
    pub(crate) value: String,
    pub(crate) created_by: SurfaceCreator,
    pub(crate) out_of_scope_reason: Option<String>,
    pub(crate) id: String,
    pub(crate) definition: Option<beale_contracts::v1::SurfaceDefinition>,
    pub(crate) relationships: Vec<beale_contracts::v1::SurfaceRelationship>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImportTranscriptEntry {
    pub(crate) kind: beale_contracts::v1::WorkspaceImportEventKind,
    pub(crate) text: String,
    pub(crate) reasoning_item: (u64, u64),
}

pub(crate) struct WorkspaceDraft {
    pub(crate) mode: WorkspaceMode,
    pub(crate) tab: CreationTab,
    unlocked: usize,
    pub(crate) import_source: ImportSource,
    pub(crate) local_directory: TextEdit,
    pub(crate) research_kit: ResearchKit,
    pub(crate) import_instructions: TextEdit,
    pub(crate) import_identifier: TextEdit,
    pub(crate) import_policy: String,
    pub(crate) logo_rgba: Vec<u8>,
    pub(crate) import_completed: bool,
    imported_kit: Option<ResearchKit>,
    imported_input: String,
    pub(crate) import_pending_id: Option<uuid::Uuid>,
    pub(crate) import_cancel: Option<tokio::sync::oneshot::Sender<()>>,
    pub(crate) import_transcript: Vec<ImportTranscriptEntry>,
    pub(crate) name: TextEdit,
    pub(crate) directory: TextEdit,
    pub(crate) basic_dialog: Option<BasicEdit>,
    pub(crate) basic_dialog_value: TextEdit,
    pub(crate) basic_dialog_error: Option<&'static str>,
    pub(crate) guidance: TextEdit,
    pub(crate) surface_kind: SurfaceKind,
    pub(crate) surface_value: TextEdit,
    pub(crate) surface_type_id: TextEdit,
    pub(crate) surface_name: TextEdit,
    pub(crate) surface_locator_kind: TextEdit,
    pub(crate) surface_locator_value: TextEdit,
    pub(crate) surface_description: TextEdit,
    next_surface_draft_number: u64,
    pub(crate) surfaces: Vec<Surface>,
    pub(crate) surface_dialog_scope: Option<SurfaceScope>,
    surface_error: Option<&'static str>,
    pub(crate) cancel_dialog_open: bool,
    pub(crate) rule_value: TextEdit,
    pub(crate) rules: Vec<String>,
    pub(crate) error: Option<&'static str>,
}

impl Default for WorkspaceDraft {
    fn default() -> Self {
        Self {
            mode: WorkspaceMode::Security,
            tab: CreationTab::Import,
            unlocked: 0,
            import_source: ImportSource::None,
            local_directory: TextEdit::new(""),
            research_kit: ResearchKit::default(),
            import_instructions: TextEdit::new(""),
            import_identifier: TextEdit::new(""),
            import_policy: String::new(),
            logo_rgba: Vec::new(),
            import_completed: false,
            imported_kit: None,
            imported_input: String::new(),
            import_pending_id: None,
            import_cancel: None,
            import_transcript: Vec::new(),
            name: TextEdit::new(""),
            directory: TextEdit::new(""),
            basic_dialog: None,
            basic_dialog_value: TextEdit::new(""),
            basic_dialog_error: None,
            guidance: TextEdit::new(""),
            surface_kind: SurfaceKind::default(),
            surface_value: TextEdit::new(""),
            surface_type_id: TextEdit::new(""),
            surface_name: TextEdit::new(""),
            surface_locator_kind: TextEdit::new("freeform"),
            surface_locator_value: TextEdit::new(""),
            surface_description: TextEdit::new(""),
            next_surface_draft_number: 1,
            surfaces: Vec::new(),
            surface_dialog_scope: None,
            surface_error: None,
            cancel_dialog_open: false,
            rule_value: TextEdit::new(""),
            rules: Vec::new(),
            error: None,
        }
    }
}

impl WorkspaceDraft {
    pub(crate) fn select_mode(&mut self, mode: WorkspaceMode) {
        if self.import_pending_id.is_some()
            || self.mode == mode
            || (self.import_source == ImportSource::ResearchKit && mode != WorkspaceMode::Security)
        {
            return;
        }
        self.mode = mode;
        self.import_completed = false;
        self.error = None;
    }
    pub(crate) fn select_research_kit(&mut self, kit: ResearchKit) {
        if self.import_pending_id.is_some() || self.research_kit == kit {
            return;
        }
        self.research_kit = kit;
        self.import_identifier.clear();
        self.import_policy.clear();
        self.import_completed = false;
        self.imported_input.clear();
        self.error = None;
    }

    pub(crate) fn append_import_event(
        &mut self,
        kind: beale_contracts::v1::WorkspaceImportEventKind,
        text: String,
        reasoning_item: (u64, u64),
    ) {
        use beale_contracts::v1::WorkspaceImportEventKind;
        if kind == WorkspaceImportEventKind::ReasoningDelta
            && let Some(last) = self.import_transcript.last_mut()
            && last.kind == kind
            && last.reasoning_item == reasoning_item
        {
            last.text.push_str(&text);
        } else {
            self.import_transcript.push(ImportTranscriptEntry {
                kind,
                reasoning_item,
                text: if kind == WorkspaceImportEventKind::ReasoningDelta {
                    text
                } else {
                    text.trim().to_owned()
                },
            });
        }
        while self.import_transcript.len() > 128
            || self
                .import_transcript
                .iter()
                .map(|entry| entry.text.len())
                .sum::<usize>()
                > 24_000
        {
            self.import_transcript.remove(0);
        }
    }

    pub(crate) fn apply_import(
        &mut self,
        result: beale_contracts::v1::WorkspaceImportResult,
    ) -> Result<(), &'static str> {
        use beale_contracts::v1::SurfaceScope as WireScope;
        if result.name.trim().is_empty()
            || result.name.chars().count() > 200
            || result.name.chars().any(char::is_control)
            || result.guidance.len() > 20_000
            || result.surfaces.len() > beale_contracts::MAX_WORKSPACE_SURFACES
            || result.rules.len() > 128
            || result.source_policy.len() > 256_000
            || !beale_contracts::workspace_logo::valid(&result.logo_rgba)
            || (self.import_source == ImportSource::ResearchKit
                && (result.research_kit_id != self.research_kit.id()
                    || result.source_identifier.is_empty()))
            || (self.import_source != ImportSource::ResearchKit
                && (!result.research_kit_id.is_empty()
                    || !result.source_identifier.is_empty()
                    || !result.source_policy.is_empty()))
            || (self.import_source != ImportSource::ResearchKit && !result.logo_rgba.is_empty())
            || result
                .rules
                .iter()
                .any(|rule| rule.is_empty() || rule.len() > 2_000)
        {
            return Err("The model returned an incomplete import.");
        }
        let mut surfaces = Vec::with_capacity(result.surfaces.len());
        for item in result.surfaces {
            let definition = item
                .definition
                .ok_or("The model returned a surface without a definition.")?;
            let value = definition
                .locator
                .as_ref()
                .ok_or("The model returned a surface without a locator.")?
                .value
                .clone();
            if value.trim().is_empty() || value.len() > 2_000 || value.chars().any(char::is_control)
            {
                return Err("The model returned an invalid surface.");
            }
            let kind = match definition.type_id.as_str() {
                "repository" | "code.module" | "code.package" | "code.file" => {
                    SurfaceKind::Repository
                }
                "documentation" => SurfaceKind::Documentation,
                "binary" | "configuration" => SurfaceKind::Binary,
                "service" | "api.endpoint" => SurfaceKind::Service,
                "domain" | "host" => SurfaceKind::Domain,
                _ => SurfaceKind::Other,
            };
            let scope = match WireScope::try_from(definition.scope) {
                Ok(WireScope::InScope) => SurfaceScope::InScope,
                Ok(WireScope::OutOfScope) => SurfaceScope::OutOfScope,
                _ => return Err("The model returned an unknown surface scope."),
            };
            surfaces.push(Surface {
                kind,
                scope,
                value,
                created_by: SurfaceCreator::Agent,
                out_of_scope_reason: (scope == SurfaceScope::OutOfScope)
                    .then_some(definition.out_of_scope_reason.clone()),
                id: item.id,
                definition: Some(definition),
                relationships: item.relationships,
            });
        }
        self.name = TextEdit::new(result.name);
        self.guidance = TextEdit::new(result.guidance);
        if self.import_source == ImportSource::ResearchKit {
            self.import_identifier = TextEdit::new(result.source_identifier);
            self.import_policy = result.source_policy;
            self.logo_rgba = result.logo_rgba;
        }
        self.imported_input = match self.import_source {
            ImportSource::ResearchKit => self.import_identifier.text.trim(),
            ImportSource::CustomInstructions => self.import_instructions.text.trim(),
            ImportSource::None | ImportSource::LocalDirectory => "",
        }
        .to_owned();
        self.import_completed = true;
        self.imported_kit =
            (self.import_source == ImportSource::ResearchKit).then_some(self.research_kit);
        self.surfaces = surfaces;
        self.rules = result.rules;
        self.unlocked = self.unlocked.max(CreationTab::Foundation.index());
        Ok(())
    }

    fn open_basic_dialog(&mut self, edit: BasicEdit) {
        self.basic_dialog_value = TextEdit::new(match edit {
            BasicEdit::Name => &self.name.text,
            BasicEdit::Directory => &self.directory.text,
        });
        self.basic_dialog_error = None;
        self.basic_dialog = Some(edit);
    }

    pub(crate) fn close_basic_dialog(&mut self) {
        self.basic_dialog = None;
        self.basic_dialog_value.clear();
        self.basic_dialog_error = None;
    }

    fn apply_basic_dialog(&mut self) {
        let Some(edit) = self.basic_dialog else {
            return;
        };
        let value = self.basic_dialog_value.text.trim();
        match edit {
            BasicEdit::Name => {
                if value.is_empty()
                    || value.chars().count() > 200
                    || value.chars().any(char::is_control)
                {
                    self.basic_dialog_error = Some("Enter a name of at most 200 characters.");
                    return;
                }
                self.name = TextEdit::new(value);
            }
            BasicEdit::Directory => {
                let path = if let Some(relative) = value
                    .strip_prefix("~/")
                    .or_else(|| value.strip_prefix("~\\"))
                {
                    home_directory().map(|home| home.join(relative))
                } else {
                    Some(std::path::PathBuf::from(value))
                };
                let Some(path) = path.filter(|path| path.is_absolute()) else {
                    self.basic_dialog_error = Some("Use an absolute directory or ~/ path.");
                    return;
                };
                self.directory = TextEdit::new(path.to_string_lossy());
            }
        }
        self.error = None;
        self.close_basic_dialog();
    }
    fn open_surface_dialog(&mut self, scope: SurfaceScope) {
        self.surface_kind = SurfaceKind::default();
        self.surface_value.clear();
        self.surface_type_id.clear();
        self.surface_name.clear();
        self.surface_locator_kind = TextEdit::new("freeform");
        self.surface_locator_value.clear();
        self.surface_description.clear();
        self.surface_error = None;
        self.surface_dialog_scope = Some(scope);
    }

    pub(crate) fn close_surface_dialog(&mut self) {
        self.surface_dialog_scope = None;
        self.surface_value.clear();
        self.surface_description.clear();
        self.surface_error = None;
    }

    fn close_cancel_dialog(&mut self) {
        self.cancel_dialog_open = false;
    }

    fn validate_tab(&self, tab: CreationTab) -> Option<&'static str> {
        if self.mode != WorkspaceMode::Security && self.import_source == ImportSource::ResearchKit {
            return Some("Security Research Kits require Security Mode.");
        }
        match tab {
            CreationTab::Import
                if self.import_source == ImportSource::ResearchKit
                    && self.import_identifier.text.trim().is_empty() =>
            {
                Some("Enter a program identifier.")
            }
            CreationTab::Import
                if self.import_source == ImportSource::ResearchKit
                    && self.import_identifier.text.len() > 200 =>
            {
                Some("Program identifiers must be at most 200 characters.")
            }
            CreationTab::Import
                if self.import_source == ImportSource::CustomInstructions
                    && self.import_instructions.text.trim().is_empty() =>
            {
                Some("Enter custom instructions to import.")
            }
            CreationTab::Import
                if self.import_source == ImportSource::CustomInstructions
                    && self.import_instructions.text.len() > 16_384 =>
            {
                Some("Custom instructions must be at most 16 KB.")
            }
            CreationTab::Foundation if self.name.text.trim().is_empty() => {
                Some("Workspace name is required.")
            }
            CreationTab::Foundation if self.name.text.trim().chars().count() > 200 => {
                Some("Workspace name must be at most 200 characters.")
            }
            CreationTab::Foundation if self.directory.text.trim().is_empty() => {
                Some("Choose a workspace directory.")
            }
            CreationTab::Foundation
                if !std::path::Path::new(self.directory.text.trim()).is_absolute() =>
            {
                Some("Use an absolute workspace directory.")
            }
            CreationTab::Rules
                if self.rules.is_empty()
                    && !self
                        .surfaces
                        .iter()
                        .any(|surface| surface.scope == SurfaceScope::InScope) =>
            {
                Some("Add a rule that records the authorized scope.")
            }
            _ => None,
        }
    }

    fn validate_current(&self) -> Option<&'static str> {
        self.validate_tab(self.tab)
    }

    pub(crate) fn validate_submission(&self) -> Option<&'static str> {
        (self.import_source == ImportSource::ResearchKit && !self.has_completed_import())
            .then_some("Import the selected program before creating this workspace.")
            .or_else(|| {
                (self.import_source == ImportSource::CustomInstructions
                    && !self.has_completed_import())
                .then_some("Import the custom instructions before creating this workspace.")
            })
            .or_else(|| self.validate_tab(CreationTab::Foundation))
            .or_else(|| self.validate_tab(CreationTab::Rules))
    }

    fn has_completed_import(&self) -> bool {
        self.import_completed
            && (self.import_source != ImportSource::ResearchKit
                || self.imported_kit == Some(self.research_kit))
            && self.imported_input
                == match self.import_source {
                    ImportSource::ResearchKit => self.import_identifier.text.trim(),
                    ImportSource::CustomInstructions => self.import_instructions.text.trim(),
                    ImportSource::None | ImportSource::LocalDirectory => "",
                }
    }

    fn add_surface(&mut self) {
        use beale_contracts::v1::{SurfaceDefinition, SurfaceLocator};
        let Some(scope) = self.surface_dialog_scope else {
            return;
        };
        let value = self.surface_value.text.trim();
        if value.is_empty() {
            self.surface_error = Some("Enter a surface.");
        } else if self.surfaces.iter().any(|surface| {
            surface.kind == self.surface_kind
                && if self.surface_kind == SurfaceKind::Domain {
                    surface.value.eq_ignore_ascii_case(value)
                } else {
                    surface.value == value
                }
        }) {
            self.surface_error = Some("That surface is already listed.");
        } else {
            let type_id = if self.surface_type_id.text.trim().is_empty() {
                match self.surface_kind {
                    SurfaceKind::Repository => "repository",
                    SurfaceKind::Documentation => "documentation",
                    SurfaceKind::Binary => "binary",
                    SurfaceKind::Service => "service",
                    SurfaceKind::Domain => "domain",
                    SurfaceKind::Other => "other",
                }
                .to_owned()
            } else {
                self.surface_type_id.text.trim().to_owned()
            };
            let definition = SurfaceDefinition {
                target_snapshots: vec![],
                research_question: None,
                type_id,
                name: self.surface_name.text.trim().to_owned(),
                locator: Some(SurfaceLocator {
                    kind: self.surface_locator_kind.text.trim().to_owned(),
                    value: if self.surface_locator_value.text.trim().is_empty() {
                        value.to_owned()
                    } else {
                        self.surface_locator_value.text.trim().to_owned()
                    },
                }),
                scope: if scope == SurfaceScope::InScope {
                    beale_contracts::v1::SurfaceScope::InScope
                } else {
                    beale_contracts::v1::SurfaceScope::OutOfScope
                } as i32,
                scope_state: beale_contracts::v1::SurfaceScopeState::Approved as i32,
                description: self.surface_description.text.trim().to_owned(),
                out_of_scope_reason: if scope == SurfaceScope::OutOfScope {
                    "Set at workspace creation".to_owned()
                } else {
                    String::new()
                },
                evidence_refs: Vec::new(),
            };
            let id = loop {
                let candidate = format!("M{}", self.next_surface_draft_number);
                self.next_surface_draft_number += 1;
                if !self.surfaces.iter().any(|surface| surface.id == candidate) {
                    break candidate;
                }
            };
            self.surfaces.push(Surface {
                kind: self.surface_kind,
                scope,
                value: value.to_owned(),
                created_by: SurfaceCreator::User,
                out_of_scope_reason: (scope == SurfaceScope::OutOfScope)
                    .then(|| "Set at workspace creation".to_owned()),
                id,
                definition: Some(definition),
                relationships: Vec::new(),
            });
            self.close_surface_dialog();
            self.error = None;
        }
    }

    fn add_rule(&mut self) {
        let value = self.rule_value.text.trim();
        if value.is_empty() {
            self.error = Some("Enter a workspace rule.");
        } else if value.chars().count() > 2_000 {
            self.error = Some("Workspace rules must be at most 2,000 characters.");
        } else if self.rules.iter().any(|rule| rule == value) {
            self.error = Some("That rule is already listed.");
        } else {
            self.rules.push(value.to_owned());
            self.rule_value.clear();
            self.error = None;
        }
    }
}

pub(crate) fn advance(state: &mut State, tx: &mut Tx) {
    if state.workspace_draft.import_pending_id.is_some() || state.workspace_create_busy {
        return;
    }
    if state.workspace_draft.import_source == ImportSource::LocalDirectory {
        crate::workspace_registration::start_local_import(state);
        return;
    }
    if let Some(error) = state.workspace_draft.validate_current() {
        state.workspace_draft.error = Some(error);
        return;
    }
    if state.workspace_draft.tab == CreationTab::Import
        && matches!(
            state.workspace_draft.import_source,
            ImportSource::CustomInstructions | ImportSource::ResearchKit
        )
        && !state.workspace_draft.has_completed_import()
    {
        crate::start_workspace_import(state);
        return;
    }
    if let Some(next) = state
        .workspace_draft
        .tab
        .next(crate::extensions_view::surfaces_enabled_for_creation(state))
    {
        state.workspace_draft.error = None;
        state.workspace_draft.unlocked = state.workspace_draft.unlocked.max(next.index());
        state.navigate_to(ViewLocation::WorkspaceCreation(next));
        tx.scroll_to_y("workspace-scroll", 0.0);
    }
}

fn import_source_option(state: &State, source: ImportSource, theme: ThemeStyle<'_>) -> El {
    let selected = state.workspace_draft.import_source == source;
    let compatible = source != ImportSource::ResearchKit
        || state.workspace_draft.mode == WorkspaceMode::Security;
    let description = if compatible {
        source.description()
    } else {
        "Available in Security Mode. Change Mode above to use a security Research Kit."
    };
    let kit_selected = source == ImportSource::ResearchKit && selected;
    let option = form_item_row()
        .key(format!("workspace-import-source-{}", source.label()))
        .disabled(!compatible);
    let option = if kit_selected {
        option
    } else {
        option.role("radio").label(source.label()).help(description)
    };
    let title = text(source.label())
        .font(form_label_font())
        .color(theme.color("#e2e2e2"));
    let description_text = text(description)
        .wrap()
        .font(ui_font(14.0, 400.0))
        .color(theme.color("#969696"));
    let label = col()
        .min_w(0.0)
        .gap(4.0)
        .child(if kit_selected {
            title.max_w(300.0)
        } else {
            title
        })
        .child(if kit_selected {
            description_text.max_w(300.0)
        } else {
            description_text
        });
    let mut option = option.child(if kit_selected {
        label.w(300.0).max_w(300.0).shrink()
    } else {
        label.grow(1.0)
    });
    if kit_selected {
        option = option.child(
            row().grow(1.0).justify_end().child(
                selection_button(
                    state.workspace_draft.research_kit.name(),
                    state.selection_menu == Some(SelectionMenu::ResearchKit),
                    |s| {
                        if s.workspace_draft.import_pending_id.is_none() {
                            toggle_selection_menu(s, SelectionMenu::ResearchKit);
                        }
                    },
                    theme,
                )
                .key("workspace-research-kit-control"),
            ),
        );
    }
    let option = option.child(
        el().size(18.0, 18.0)
            .key(format!("workspace-import-source-radio-{}", source.label()))
            .role("radio")
            .label(source.label())
            .help(description)
            .radius(9.0)
            .center()
            .border(
                1.0,
                theme.color(if selected { "#c8c8c8" } else { "#555555" }),
            )
            .child(if selected {
                el().size(8.0, 8.0).radius(4.0).fill(theme.color("#e2e2e2"))
            } else {
                el()
            }),
    );
    if kit_selected {
        option
    } else {
        option.on_press(move |s: &mut State| {
            if s.workspace_draft.import_pending_id.is_none() && !s.workspace_create_busy {
                if source == ImportSource::ResearchKit
                    && s.workspace_draft.mode != WorkspaceMode::Security
                {
                    return;
                }
                if s.workspace_draft.import_source != source {
                    s.workspace_draft.import_completed = false;
                    s.workspace_draft.import_policy.clear();
                    s.workspace_draft.imported_input.clear();
                }
                s.workspace_draft.import_source = source;
                if source == ImportSource::ResearchKit && !s.workspace_draft.research_kit.enabled(s)
                {
                    s.workspace_draft.research_kit = ResearchKit::ALL
                        .into_iter()
                        .find(|kit| kit.enabled(s))
                        .unwrap_or_default();
                }
                s.workspace_draft.error = None;
                s.workspace_create_error.clear();
            }
        })
    }
}

fn import(state: &State, theme: ThemeStyle<'_>) -> Vec<El> {
    let mut forms = vec![settings_form(
        FormSpec {
            key: "workspace-import-source-form",
            heading: "Import Source",
        },
        ImportSource::ALL
            .into_iter()
            .filter(|source| {
                *source != ImportSource::ResearchKit
                    || ResearchKit::ALL.into_iter().any(|kit| kit.enabled(state))
            })
            .map(|source| import_source_option(state, source, theme)),
        theme,
    )];
    if state.workspace_draft.import_source != ImportSource::LocalDirectory {
        forms.insert(
            0,
            settings_form(
                FormSpec {
                    key: "workspace-import-mode-form",
                    heading: "Research Domain",
                },
                [mode_control(state, theme)],
                theme,
            ),
        );
    }
    match state.workspace_draft.import_source {
        ImportSource::None => {}
        ImportSource::LocalDirectory => {
            forms.push(settings_form(FormSpec { key: "workspace-local-directory-form", heading: "Local Directory" },
                [row_with_control("Workspace Directory", "Select the existing folder containing workspace.json. Files will remain in this directory.",
                    row().gap(8.0).center_y()
                        .child(field(&state.workspace_draft.local_directory, "workspace-local-directory", "Workspace directory", "Workspace directory", theme, |state| &mut state.workspace_draft.local_directory).w(300.0).disabled(state.workspace_create_busy))
                        .child(icon_action_button("workspace-local-directory-picker", "Choose existing workspace directory", &FOLDER_OPEN, theme)
                            .disabled(state.workspace_create_busy)
                            .on_press(|_: &mut State, tx: &mut Tx| {
                                tx.open_folder(FileDialogOptions { title: "Choose Existing Workspace".to_owned(), ..Default::default() }, |state: &mut State, result, _| {
                                    if state.primary_view != crate::PrimaryView::WorkspaceCreation || state.workspace_create_busy || state.workspace_draft.import_source != ImportSource::LocalDirectory { return; }
                                    match result {
                                        Ok(Some(path)) => { state.workspace_draft.local_directory = TextEdit::new(path.to_string_lossy()); state.workspace_draft.error = None; },
                                        Ok(None) => {},
                                        Err(_) => state.workspace_draft.error = Some("Could not open the folder picker."),
                                    }
                                });
                            })), theme)], theme));
        }
        ImportSource::ResearchKit => {
            let selected = state.workspace_draft.research_kit;
            forms.push(settings_form(
                FormSpec {
                    key: "workspace-import-details-form",
                    heading: "Import Details",
                },
                [col()
                    .w_full()
                    .py(12.0)
                    .gap(8.0)
                    .child(
                        text(format!("{} Program", selected.name()))
                            .font(form_label_font())
                            .color(theme.color("#e2e2e2")),
                    )
                    .child(
                        text(format!("Enter the public program identifier or {} URL. Beale imports the published scope and brief, then reviews the draft with the default large model.", selected.name()))
                            .font(ui_font(14.0, 400.0))
                            .color(theme.color("#969696")).wrap(),
                    )
                    .child(text_input(&state.workspace_draft.import_identifier, ui_font(14.0, 400.0))
                        .key("workspace-research-kit-identifier")
                        .label("Program identifier")
                        .single_line().w_full().h(36.0).padding(9.0).radius(8.0)
                        .fill(theme.color("#282828")).color(theme.color("#e2e2e2"))
                        .placeholder("example-program", theme.color("#888888"))
                        .on_edit(|s: &mut State| {
                            &mut s.workspace_draft.import_identifier
                        }))],
                theme,
            ));
        }
        ImportSource::CustomInstructions => {
            forms.push(settings_form(
                FormSpec { key: "workspace-import-details-form", heading: "Import Details" },
                [col().w_full().py(12.0).gap(8.0)
                    .child(text("Custom Instructions").font(form_label_font()).color(theme.color("#e2e2e2")))
                    .child(text("Describe the authorized research scope, relevant sources, and rules. The default large model will prepare a draft for review.").font(ui_font(14.0, 400.0)).color(theme.color("#969696")).wrap())
                    .child(text_input(&state.workspace_draft.import_instructions, ui_font(14.0, 400.0))
                        .key("workspace-import-instructions")
                        .label("Custom import instructions")
                        .w_full().h(180.0).padding(10.0).radius(8.0)
                        .fill(theme.color("#282828")).color(theme.color("#e2e2e2"))
                        .placeholder("Describe what to import", theme.color("#888888"))
                        .on_edit(|s: &mut State| &mut s.workspace_draft.import_instructions))],
                theme,
            ));
        }
    }
    forms
}

fn tab_button(spec: &TabSpec, state: &State, theme: ThemeStyle<'_>, compact: bool) -> El {
    let selected = state.workspace_draft.tab == spec.tab;
    let unlocked = spec.tab.index() <= state.workspace_draft.unlocked;
    let glyph = match spec.tab {
        CreationTab::Import => &FOLDER_OPEN,
        CreationTab::Foundation => &crate::icons::SETTINGS,
        CreationTab::Surfaces => &crate::icons::WORKSPACE_SURFACES,
        CreationTab::Rules => &crate::icons::SESSION_SIDENAV,
    };
    let button = if compact {
        crate::design::segmented_icon_tab(spec.label, glyph, selected, theme).disabled(!unlocked)
    } else {
        crate::design::segmented_tab(spec.label, Some(glyph), selected, unlocked, theme)
    }
    .key(spec.key);
    if unlocked {
        let tab = spec.tab;
        button.on_press(move |s: &mut State, tx: &mut Tx| {
            s.workspace_draft.error = None;
            s.navigate_to(ViewLocation::WorkspaceCreation(tab));
            tx.scroll_to_y("workspace-scroll", 0.0);
        })
    } else {
        button
    }
}

pub(crate) fn row_with_control(
    label: &'static str,
    description: &'static str,
    control: El,
    theme: ThemeStyle<'_>,
) -> El {
    let color = |value| theme.color(value);
    // When the label and control cannot share a line, the control wraps below the label
    // instead of squeezing the description into a narrow column.
    row()
        .w_full()
        .min_h(62.0)
        .py(10.0)
        .center_y()
        .flex_wrap()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(ROW_LABEL_MIN_WIDTH)
                .gap(4.0)
                .child(text(label).font(form_label_font()).color(color("#e2e2e2")))
                .child(
                    text(description)
                        .font(ui_font(14.0, 400.0))
                        .color(color("#969696"))
                        .wrap(),
                ),
        )
        .child(control)
}

pub(crate) fn field(
    edit: &TextEdit,
    key: &'static str,
    label: &'static str,
    placeholder: &'static str,
    theme: ThemeStyle<'_>,
    update: impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static,
) -> El {
    let font = ui_font(14.0, 400.0);
    text_input(edit, font)
        .key(key)
        .label(label)
        .clip_rounded(8.0)
        .single_line()
        .w(180.0)
        .h(32.0)
        .px(10.0)
        .py(((32.0 - font.line_px()) * 0.5).max(0.0))
        .radius(8.0)
        .continuous_corners()
        .fill(theme.color("#282828"))
        .color(theme.color("#e2e2e2"))
        .placeholder(placeholder, theme.color("#888888"))
        .on_edit(update)
}

fn mode_control(state: &State, theme: ThemeStyle<'_>) -> El {
    row_with_control(
        "Mode",
        if state.workspace_draft.import_source == ImportSource::ResearchKit {
            "Security Research Kits require Security Mode. Choose another import source to change mode."
        } else {
            "The research domain shared by every session in this workspace."
        },
        selection_button(
            state.workspace_draft.mode.label(),
            state.selection_menu == Some(SelectionMenu::WorkspaceMode),
            |s| toggle_selection_menu(s, SelectionMenu::WorkspaceMode),
            theme,
        )
        .key("workspace-mode-control")
        .disabled(state.workspace_create_busy || state.workspace_draft.import_pending_id.is_some()),
        theme,
    )
}

fn foundation(state: &State, theme: ThemeStyle<'_>) -> Vec<El> {
    let details = settings_form(
        FormSpec {
            key: "workspace-details-form",
            heading: "Basic Information",
        },
        [
            mode_control(state, theme),
            row_with_control(
                "Workspace Name",
                "The name shown throughout Beale.",
                value_with_actions(
                    "workspace-name-value",
                    state.workspace_draft.name.text.clone(),
                    320.0,
                    vec![
                        icon_action_button(
                            "workspace-name-edit",
                            "Edit workspace name",
                            &PEN,
                            theme,
                        )
                        .on_press(|s: &mut State| {
                            s.workspace_draft.open_basic_dialog(BasicEdit::Name)
                        }),
                    ],
                    theme,
                ),
                theme,
            ),
            row_with_control(
                "Workspace Logo",
                "Optional PNG, JPEG, or WebP image for this workspace.",
                row()
                    .gap(10.0)
                    .center_y()
                    .child(
                        crate::workspace_logo::preview(
                            &state.workspace_draft.logo_rgba,
                            36.0,
                            theme.color("#9d9d9d"),
                        )
                        .key("workspace-creation-logo-preview"),
                    )
                    .child(
                        form_button(
                            if state.workspace_draft.logo_rgba.is_empty() {
                                "Upload Logo"
                            } else {
                                "Replace Logo"
                            },
                            theme,
                        )
                        .key("workspace-creation-logo-upload")
                        .on_press(crate::workspace_logo::choose_for_creation),
                    )
                    .child(
                        form_button("Remove", theme)
                            .key("workspace-creation-logo-remove")
                            .disabled(state.workspace_draft.logo_rgba.is_empty())
                            .on_press(|s: &mut State| {
                                s.workspace_draft.logo_rgba.clear();
                                s.workspace_draft.error = None;
                            }),
                    ),
                theme,
            ),
            row_with_control(
                "Workspace Directory",
                "Directory for this workspace on the host.",
                value_with_actions(
                    "workspace-directory-value",
                    display_directory(&state.workspace_draft.directory.text),
                    320.0,
                    vec![
                        icon_action_button(
                            "workspace-directory-edit",
                            "Edit workspace directory",
                            &PEN,
                            theme,
                        )
                        .on_press(|s: &mut State| {
                            s.workspace_draft.open_basic_dialog(BasicEdit::Directory)
                        }),
                        icon_action_button(
                            "workspace-directory-picker",
                            "Choose workspace directory",
                            &FOLDER_OPEN,
                            theme,
                        )
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let path =
                                std::path::Path::new(s.workspace_draft.directory.text.trim());
                            let directory = path.is_dir().then(|| path.to_path_buf());
                            tx.open_folder(
                                FileDialogOptions {
                                    title: "Choose Workspace Directory".to_owned(),
                                    directory,
                                    ..Default::default()
                                },
                                |s: &mut State, result, _| {
                                    if s.primary_view != crate::PrimaryView::WorkspaceCreation {
                                        return;
                                    }
                                    match result {
                                        Ok(Some(path)) => {
                                            s.workspace_draft.directory =
                                                TextEdit::new(path.to_string_lossy());
                                            s.workspace_draft.error = None;
                                        }
                                        Ok(None) => {}
                                        Err(_) => {
                                            s.workspace_draft.error =
                                                Some("Could not open the folder picker.")
                                        }
                                    }
                                },
                            );
                        }),
                    ],
                    theme,
                ),
                theme,
            ),
            col()
                .key("workspace-guidance-row")
                .w_full()
                .py(12.0)
                .gap(8.0)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Workspace Guidance")
                                .font(form_label_font())
                                .color(theme.color("#e2e2e2")),
                        )
                        .child(
                            text("AGENTS.md instructions for research in this workspace.")
                                .font(ui_font(14.0, 400.0))
                                .color(theme.color("#969696")),
                        ),
                )
                .child(
                    col()
                        .key("workspace-guidance-editor")
                        .w_full()
                        .h(130.0)
                        .radius(8.0)
                        .clip_rounded(8.0)
                        .fill(theme.color("#282828"))
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(
                            text_input(&state.workspace_draft.guidance, ui_font(14.0, 400.0))
                                .key("workspace-guidance-input")
                                .label("Workspace guidance")
                                .w_full()
                                .padding(10.0)
                                .color(theme.color("#e2e2e2"))
                                .placeholder("Add workspace guidance", theme.color("#888888"))
                                .on_edit(|s: &mut State| &mut s.workspace_draft.guidance),
                        ),
                ),
        ],
        theme,
    );
    vec![details]
}

fn surfaces(state: &State, theme: ThemeStyle<'_>) -> Vec<El> {
    vec![
        surface_list(state, SurfaceScope::InScope, theme),
        surface_list(state, SurfaceScope::OutOfScope, theme),
    ]
}

pub(crate) fn basic_dialog(state: &State, edit: BasicEdit, theme: ThemeStyle<'_>) -> [El; 2] {
    let (title, label, placeholder, focus_return) = match edit {
        BasicEdit::Name => (
            "Edit Workspace Name",
            "Workspace Name",
            "Name",
            "workspace-name-edit",
        ),
        BasicEdit::Directory => (
            "Edit Workspace Directory",
            "Workspace Directory",
            "Absolute path or ~/ path",
            "workspace-directory-edit",
        ),
    };
    let mut body = col().w_full().gap(10.0).child(settings_form_card(
        [row_with_control(
            label,
            "Enter the value for this workspace.",
            field(
                &state.workspace_draft.basic_dialog_value,
                "workspace-basic-dialog-input",
                label,
                placeholder,
                theme,
                |s| &mut s.workspace_draft.basic_dialog_value,
            )
            .w(300.0),
            theme,
        )],
        theme,
    ));
    if let Some(error) = state.workspace_draft.basic_dialog_error {
        body = body.child(
            text(error)
                .key("workspace-basic-dialog-error")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(
            modal_dialog::footer_button("Cancel", theme)
                .key("workspace-basic-dialog-cancel")
                .on_press(|s: &mut State| s.workspace_draft.close_basic_dialog()),
        )
        .child(
            modal_dialog::footer_button("Apply", theme)
                .key("workspace-basic-dialog-apply")
                .on_press(|s: &mut State| s.workspace_draft.apply_basic_dialog()),
        );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "workspace-basic-dialog",
            title,
            width: 540.0,
            focus_return,
        },
        body,
        actions,
        theme,
        |s: &mut State| s.workspace_draft.close_basic_dialog(),
    )
}

pub(crate) fn surface_dialog(state: &State, scope: SurfaceScope, theme: ThemeStyle<'_>) -> [El; 2] {
    let kind = selection_button(
        state.workspace_draft.surface_kind.label(),
        state.selection_menu == Some(SelectionMenu::SurfaceKind),
        |s| toggle_selection_menu(s, SelectionMenu::SurfaceKind),
        theme,
    )
    .key("workspace-surface-kind-control");
    let form = settings_form_card(
        [
            row_with_control("Type", "Kind of target or source material.", kind, theme),
            row_with_control(
                "Surface",
                "Identifier, URL, or path.",
                field(
                    &state.workspace_draft.surface_value,
                    "workspace-surface-input",
                    "Surface",
                    "Enter surface",
                    theme,
                    |s| &mut s.workspace_draft.surface_value,
                ),
                theme,
            ),
            row_with_control(
                "Specific type",
                "For example code.module or api.endpoint.",
                field(
                    &state.workspace_draft.surface_type_id,
                    "workspace-surface-type-id",
                    "Specific type",
                    "repository",
                    theme,
                    |s| &mut s.workspace_draft.surface_type_id,
                ),
                theme,
            ),
            row_with_control(
                "Name",
                "Short display name; defaults to the identifier.",
                field(
                    &state.workspace_draft.surface_name,
                    "workspace-surface-name",
                    "Name",
                    "Display name",
                    theme,
                    |s| &mut s.workspace_draft.surface_name,
                ),
                theme,
            ),
            row_with_control(
                "Locator kind",
                "freeform, git_url, repository_path, url, domain, or artifact.",
                field(
                    &state.workspace_draft.surface_locator_kind,
                    "workspace-surface-locator-kind",
                    "Locator kind",
                    "freeform",
                    theme,
                    |s| &mut s.workspace_draft.surface_locator_kind,
                ),
                theme,
            ),
            row_with_control(
                "Locator",
                "Typed address or path; defaults to the identifier.",
                field(
                    &state.workspace_draft.surface_locator_value,
                    "workspace-surface-locator",
                    "Locator",
                    "Locator value",
                    theme,
                    |s| &mut s.workspace_draft.surface_locator_value,
                ),
                theme,
            ),
            row_with_control(
                "Description",
                "What this surface is and why it matters to the research.",
                field(
                    &state.workspace_draft.surface_description,
                    "workspace-surface-description",
                    "Description",
                    "Description",
                    theme,
                    |s| &mut s.workspace_draft.surface_description,
                ),
                theme,
            ),
        ],
        theme,
    );
    let mut body = col()
        .key("workspace-surface-dialog-body")
        .w_full()
        .max_h(480.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(10.0)
        .child(form);
    if let Some(error) = state.workspace_draft.surface_error {
        body = body.child(
            text(error)
                .key("workspace-surface-dialog-error")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(
            modal_dialog::footer_button("Cancel", theme)
                .key("workspace-surface-dialog-cancel")
                .on_press(|s: &mut State| s.workspace_draft.close_surface_dialog()),
        )
        .child(
            modal_dialog::footer_button("Add Surface", theme)
                .key("workspace-add-surface")
                .on_press(|s: &mut State| s.workspace_draft.add_surface()),
        );
    let focus_return = match scope {
        SurfaceScope::InScope => "workspace-add-in-scope-surface",
        SurfaceScope::OutOfScope => "workspace-add-out-of-scope-surface",
    };
    let title = match scope {
        SurfaceScope::InScope => "Add an In-Scope Surface",
        SurfaceScope::OutOfScope => "Add an Out-of-Scope Surface",
    };
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "workspace-surface-dialog",
            title,
            width: 540.0,
            focus_return,
        },
        body,
        actions,
        theme,
        |s: &mut State| s.workspace_draft.close_surface_dialog(),
    )
}

fn request_cancel(state: &mut State) {
    state.selection_menu = None;
    state.workspace_draft.cancel_dialog_open = true;
}

pub(crate) fn cancel_dialog(theme: ThemeStyle<'_>) -> [El; 2] {
    let body = text("Discard this unfinished workspace draft? Your entries will be lost.")
        .w_full()
        .wrap()
        .font(ui_font(14.0, 400.0))
        .color(theme.color("#b8b8b8"));
    let actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(
            modal_dialog::footer_button("Keep Editing", theme)
                .key("workspace-cancel-keep-editing")
                .on_press(|s: &mut State| s.workspace_draft.close_cancel_dialog()),
        )
        .child(
            modal_dialog::footer_button("Discard Workspace", theme)
                .key("workspace-cancel-discard")
                .fill(theme.color("#e07676").alpha(0.14))
                .hover(theme.color("#e07676").alpha(0.22))
                .on_press(|s: &mut State| s.cancel_workspace_creation()),
        );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "workspace-cancel-dialog",
            title: "Cancel New Workspace?",
            width: 460.0,
            focus_return: "workspace-cancel",
        },
        body,
        actions,
        theme,
        |s: &mut State| s.workspace_draft.close_cancel_dialog(),
    )
}

fn surface_list(state: &State, scope: SurfaceScope, theme: ThemeStyle<'_>) -> El {
    let mut list = col().w_full().py(12.0).gap(8.0);
    let mut count = 0;
    for (index, surface) in state.workspace_draft.surfaces.iter().enumerate() {
        if surface.scope != scope {
            continue;
        }
        count += 1;
        let mut label = format!(
            "{} · {} · {} · {}{}",
            surface.kind.label(),
            surface.value,
            surface.created_by.label(),
            if surface.created_by == SurfaceCreator::Agent {
                "Candidate"
            } else {
                "Approved"
            },
            if surface.id.is_empty() {
                String::new()
            } else {
                format!(" · {}", surface.id)
            },
        );
        if let Some(reason) = &surface.out_of_scope_reason {
            label.push_str(&format!(" · {reason}"));
        }
        if let Some(definition) = &surface.definition {
            if !definition.name.is_empty() && definition.name != surface.value {
                label.push_str(&format!(" · {}", definition.name));
            }
            if !definition.type_id.is_empty() {
                label.push_str(&format!(" · {}", definition.type_id));
            }
            if let Some(locator) = &definition.locator {
                label.push_str(&format!(" · {}: {}", locator.kind, locator.value));
            }
            if !definition.description.is_empty() {
                label.push_str(&format!(" · {}", definition.description));
            }
            if !surface.relationships.is_empty() {
                label.push_str(&format!(" · {} connections", surface.relationships.len()));
                for relationship in surface.relationships.iter().take(3) {
                    label.push_str(&format!(
                        " · {} → {}",
                        relationship.label, relationship.target_id
                    ));
                }
            }
        }
        list = list.child(
            row()
                .key(format!("workspace-surface-{index}"))
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(label)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap()
                        .font(ui_font(14.0, 400.0))
                        .color(theme.color("#e2e2e2")),
                )
                .child(
                    form_button("Remove", theme)
                        .key(format!("workspace-surface-remove-{index}"))
                        .on_press(move |s: &mut State| {
                            let removed = s.workspace_draft.surfaces.remove(index);
                            for surface in &mut s.workspace_draft.surfaces {
                                surface
                                    .relationships
                                    .retain(|relationship| relationship.target_id != removed.id);
                            }
                        }),
                ),
        );
    }
    if count == 0 {
        list = list.child(
            text("No surfaces listed.")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    let button_key = match scope {
        SurfaceScope::InScope => "workspace-add-in-scope-surface",
        SurfaceScope::OutOfScope => "workspace-add-out-of-scope-surface",
    };
    let add_button = el()
        .key(button_key)
        .role("button")
        .label(match scope {
            SurfaceScope::InScope => "Add an in-scope surface",
            SurfaceScope::OutOfScope => "Add an out-of-scope surface",
        })
        .size(26.0, 26.0)
        .center()
        .radius(8.0)
        .continuous_corners()
        .hover(theme.color("#303030"))
        .on_press(move |s: &mut State| s.workspace_draft.open_surface_dialog(scope))
        .child(icon(&PLUS, 16.0).color(theme.color("#bdbdbd")));
    settings_form_with_action(
        FormSpec {
            key: match scope {
                SurfaceScope::InScope => "workspace-in-scope-surfaces",
                SurfaceScope::OutOfScope => "workspace-out-of-scope-surfaces",
            },
            heading: match scope {
                SurfaceScope::InScope => "In-Scope Surfaces",
                SurfaceScope::OutOfScope => "Out-of-Scope Surfaces",
            },
        },
        [list],
        Some(add_button),
        theme,
    )
}

fn rules(state: &State, theme: ThemeStyle<'_>) -> Vec<El> {
    let editor = settings_form(
        FormSpec {
            key: "workspace-rules-form",
            heading: "Workspace Rules",
        },
        [row_with_control(
            "New Rule",
            "Operating constraint for research sessions.",
            field(
                &state.workspace_draft.rule_value,
                "workspace-rule-input",
                "New rule",
                "Add a rule",
                theme,
                |s| &mut s.workspace_draft.rule_value,
            ),
            theme,
        )],
        theme,
    );
    let mut list = col().key("workspace-rule-list").w_full().gap(8.0);
    for (index, rule) in state.workspace_draft.rules.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("workspace-rule-{index}"))
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(rule.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap()
                        .font(ui_font(14.0, 400.0))
                        .color(theme.color("#e2e2e2")),
                )
                .child(
                    form_button("Remove", theme)
                        .key(format!("workspace-rule-remove-{index}"))
                        .on_press(move |s: &mut State| {
                            s.workspace_draft.rules.remove(index);
                        }),
                ),
        );
    }
    if state.workspace_draft.rules.is_empty() {
        list = list.child(
            text("No workspace rules recorded.")
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    vec![
        editor,
        row().w_full().child(el().grow(1.0)).child(
            form_button("Add Rule", theme)
                .key("workspace-add-rule")
                .on_press(|s: &mut State| s.workspace_draft.add_rule()),
        ),
        settings_form(
            FormSpec {
                key: "workspace-recorded-rules",
                heading: "Recorded Rules",
            },
            [col().w_full().py(12.0).child(list)],
            theme,
        ),
    ]
}

fn creation_actions(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut actions = row().key("workspace-creation-actions").gap(8.0);
    let cancel = form_button("Cancel", theme).key("workspace-cancel");
    actions = actions.child(
        if state.workspace_create_busy || state.workspace_draft.import_pending_id.is_some() {
            cancel
        } else {
            cancel.on_press(request_cancel)
        },
    );
    if state.workspace_draft.import_source == ImportSource::LocalDirectory {
        return actions.child(
            crate::design::primary_button(
                if state.workspace_create_busy {
                    "Importing…"
                } else {
                    "Import Workspace"
                },
                theme,
            )
            .key("workspace-local-import")
            .disabled(
                state.workspace_create_busy
                    || !matches!(state.connection, crate::ConnectionStatus::Connected { .. }),
            )
            .on_press(crate::workspace_registration::start_local_import),
        );
    }
    if state
        .workspace_draft
        .tab
        .next(crate::extensions_view::surfaces_enabled_for_creation(state))
        .is_some()
    {
        let next = crate::design::primary_button(
            if state.workspace_draft.import_pending_id.is_some() {
                "Preparing…"
            } else {
                "Next"
            },
            theme,
        )
        .key("workspace-next");
        actions = actions.child(if state.workspace_draft.import_pending_id.is_some() {
            next
        } else {
            next.on_press(advance)
        });
    } else {
        let ready = matches!(state.connection, crate::ConnectionStatus::Connected { .. })
            && !state.workspace_create_busy;
        actions = actions.child(if ready {
            crate::design::primary_button("Create Workspace", theme)
                .key("workspace-create")
                .on_press(crate::start_workspace_create)
        } else {
            row()
                .key("workspace-create-disabled")
                .role("button")
                .label("Create Workspace unavailable")
                .h(26.0)
                .px(12.0)
                .center()
                .radius(8.0)
                .continuous_corners()
                .fill(theme.color("#282828"))
                .child(
                    text(if state.workspace_create_busy {
                        "Creating…"
                    } else {
                        "Create Workspace"
                    })
                    .font(ui_font(14.0, 550.0))
                    .color(theme.color("#777777")),
                )
        });
    }
    actions
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, page_width: f32) -> El {
    let color = |value| theme.color(value);
    let mut page = col()
        .key("workspace-creation-page")
        .w_full()
        .max_w(960.0)
        .self_center()
        .gap(crate::design::PAGE_GAP)
        .child({
            let compact_tabs = page_width < 800.0;
            let mut tabs = crate::design::segmented_control(theme)
                .key("workspace-creation-tabs")
                .label("New Workspace views");
            for spec in &TABS {
                if state.workspace_draft.import_source == ImportSource::LocalDirectory
                    && spec.tab != CreationTab::Import
                {
                    continue;
                }
                if spec.tab == CreationTab::Surfaces
                    && !crate::extensions_view::surfaces_enabled_for_creation(state)
                {
                    continue;
                }
                tabs = tabs.child(tab_button(spec, state, theme, compact_tabs));
            }
            row()
                .key("workspace-creation-header")
                .w_full()
                .center_y()
                .flex_wrap()
                .gap(12.0)
                .child(
                    row().h(40.0).pr(10.0).center_y().child(
                        text("New Workspace")
                            .key("workspace-creation-title")
                            .role("heading")
                            .fade_truncate()
                            .font(view_title_font())
                            .color(color("#f2f2f2")),
                    ),
                )
                .child(tabs)
                .child(el().grow(1.0).min_w(8.0))
                .child(creation_actions(state, theme))
        });
    let forms = match state.workspace_draft.tab {
        CreationTab::Import => import(state, theme),
        CreationTab::Foundation => foundation(state, theme),
        CreationTab::Surfaces => surfaces(state, theme),
        CreationTab::Rules => rules(state, theme),
    };
    for form in forms {
        page = page.child(form);
    }
    if let Some(error) = state.workspace_draft.error {
        page = page.child(
            text(error)
                .key("workspace-creation-error")
                .font(ui_font(14.0, 400.0))
                .color(color("#e07676")),
        );
    }
    if !state.workspace_create_error.is_empty() {
        page = page.child(
            text(state.workspace_create_error.clone())
                .key("workspace-create-error")
                .font(ui_font(14.0, 400.0))
                .color(color("#e07676")),
        );
    }
    if state.workspace_draft.tab == CreationTab::Rules
        && !matches!(state.connection, crate::ConnectionStatus::Connected { .. })
    {
        page = page.child(
            text("Connect to the app-server to create this workspace.")
                .key("workspace-create-note")
                .font(ui_font(13.0, 400.0))
                .color(color("#969696")),
        );
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_transcript_keeps_reasoning_items_and_activity_separate() {
        use beale_contracts::v1::WorkspaceImportEventKind as Kind;
        let mut draft = WorkspaceDraft::default();
        draft.append_import_event(Kind::Progress, "Fetching example scope…\n".into(), (0, 0));
        draft.append_import_event(Kind::ReasoningDelta, "First ".into(), (0, 0));
        draft.append_import_event(Kind::ReasoningDelta, "summary".into(), (0, 0));
        draft.append_import_event(Kind::ReasoningDelta, "Second summary".into(), (0, 1));
        draft.append_import_event(Kind::ToolCall, "Read example file".into(), (0, 0));
        draft.append_import_event(Kind::Commentary, "Checking the draft.".into(), (0, 0));
        assert_eq!(draft.import_transcript.len(), 5);
        assert_eq!(draft.import_transcript[1].text, "First summary");
        assert_eq!(draft.import_transcript[2].text, "Second summary");
        assert_eq!(draft.import_transcript[3].kind, Kind::ToolCall);
        assert_eq!(draft.import_transcript[4].kind, Kind::Commentary);
    }

    #[test]
    fn completed_hackerone_import_survives_tab_revisit_and_detects_identifier_changes() {
        use rune::{Env, Runtime};
        let mut runtime = Runtime::new(
            State::default(),
            crate::view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.state.start_workspace_creation();
        runtime.state.research_kit_enabled = true;
        runtime.update(|state, _| state.workspace_draft.import_source = ImportSource::ResearchKit);
        runtime.state.workspace_draft.import_identifier = TextEdit::new("example-program");
        runtime
            .state
            .workspace_draft
            .apply_import(beale_contracts::v1::WorkspaceImportResult {
                name: "Example Program".to_owned(),
                guidance: "Use only synthetic scope.".to_owned(),
                rules: vec!["Test only example.test.".to_owned()],
                research_kit_id: "hackerone".to_owned(),
                source_identifier: "example-program".to_owned(),
                source_policy: "Synthetic program policy.".to_owned(),
                logo_rgba: vec![42; beale_contracts::workspace_logo::BYTE_LEN],
                ..Default::default()
            })
            .unwrap();
        runtime.state.workspace_draft.directory = TextEdit::new(
            std::env::temp_dir()
                .join("example-workspace")
                .to_string_lossy(),
        );
        let click = |runtime: &mut Runtime<State>, key: &str| {
            runtime.update(|_, tx| {
                tx.instant();
                tx.scroll_into_view(key);
            });
            runtime.frame(0.0);
            let (x, y) = runtime.find(key).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
        };
        runtime.frame(0.0);
        click(&mut runtime, "workspace-next");
        assert_eq!(runtime.state.workspace_draft.tab, CreationTab::Foundation);
        click(&mut runtime, "workspace-tab-import");
        assert_eq!(runtime.state.workspace_draft.tab, CreationTab::Import);
        click(&mut runtime, "workspace-next");
        assert_eq!(runtime.state.workspace_draft.tab, CreationTab::Foundation);
        assert!(runtime.state.workspace_draft.import_pending_id.is_none());
        assert!(crate::workspaces::request_from_draft(&runtime.state.workspace_draft).is_ok());
        runtime.state.workspace_draft.import_identifier = TextEdit::new("different-program");
        assert_eq!(
            runtime.state.workspace_draft.validate_submission(),
            Some("Import the selected program before creating this workspace.")
        );
        runtime.state.workspace_draft.import_identifier = TextEdit::new("example-program");
        assert!(
            runtime
                .state
                .workspace_draft
                .validate_submission()
                .is_none()
        );
    }

    #[test]
    fn workspace_mode_picker_updates_identity_and_respects_import_state() {
        use rune::{Env, Runtime};
        let mut state = State::default();
        state.start_workspace_creation();
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("workspace-mode-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::WorkspaceMode)
        );
        let items = crate::selection_menu_items(&runtime.state, SelectionMenu::WorkspaceMode);
        assert_eq!(items.len(), 6);
        runtime.update(|state, tx| {
            crate::choose_selection_menu_item(
                state,
                SelectionMenu::WorkspaceMode,
                (WorkspaceMode::Mathematics as i32).to_string(),
                tx,
            );
        });
        assert_eq!(
            runtime.state.workspace_draft.mode,
            WorkspaceMode::Mathematics
        );
        runtime.update(|_, tx| {
            tx.instant();
            tx.scroll_into_view("workspace-import-source-Research Kit");
        });
        runtime.frame(0.0);
        let (x, y) = runtime
            .find("workspace-import-source-Research Kit")
            .unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.workspace_draft.mode,
            WorkspaceMode::Mathematics
        );
        assert_eq!(
            runtime.state.workspace_draft.import_source,
            ImportSource::None
        );
        runtime.state.workspace_draft.import_source = ImportSource::CustomInstructions;
        runtime.state.workspace_draft.import_completed = true;
        runtime
            .state
            .workspace_draft
            .select_mode(WorkspaceMode::History);
        assert!(!runtime.state.workspace_draft.import_completed);
        runtime.state.workspace_draft.import_pending_id = Some(uuid::Uuid::new_v4());
        runtime
            .state
            .workspace_draft
            .select_mode(WorkspaceMode::Ciphers);
        assert_eq!(runtime.state.workspace_draft.mode, WorkspaceMode::History);
        runtime.state.workspace_draft.import_pending_id = None;
        runtime.state.workspace_draft.import_source = ImportSource::ResearchKit;
        assert_eq!(
            crate::selection_menu_items(&runtime.state, SelectionMenu::WorkspaceMode).len(),
            1
        );
    }

    #[test]
    fn research_kit_selection_routes_bugcrowd_and_invalidates_old_imports() {
        use rune::{Env, Runtime};
        let mut state = State::default();
        state.start_workspace_creation();
        let mut runtime = Runtime::new(state, crate::view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("workspace-research-kit-control").is_none());
        let (x, y) = runtime
            .find("workspace-import-source-Research Kit")
            .unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.workspace_draft.import_source,
            ImportSource::ResearchKit
        );
        let (control, _) = runtime.presented("workspace-research-kit-control").unwrap();
        let (radio, _) = runtime
            .presented("workspace-import-source-radio-Research Kit")
            .unwrap();
        assert!(control[0] + control[2] < radio[0]);
        assert!((control[1] + control[3] / 2.0 - radio[1] - radio[3] / 2.0).abs() < 1.0);
        let (x, y) = runtime.find("workspace-research-kit-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::ResearchKit)
        );
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.workspace_draft.research_kit,
            ResearchKit::Bugcrowd
        );
        assert!(runtime.find("workspace-research-kit-identifier").is_some());
        runtime
            .state
            .workspace_draft
            .apply_import(beale_contracts::v1::WorkspaceImportResult {
                name: "Example Program".to_owned(),
                rules: vec!["Test only example.test.".to_owned()],
                research_kit_id: "bugcrowd".to_owned(),
                source_identifier: "example-program".to_owned(),
                source_policy: "Synthetic brief.".to_owned(),
                ..Default::default()
            })
            .unwrap();
        assert!(runtime.state.workspace_draft.has_completed_import());
        runtime.frame(0.0);
        let (x, y) = runtime.find("workspace-research-kit-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        let (x, y) = runtime.find("selection-menu-item-0").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(!runtime.state.workspace_draft.has_completed_import());
        assert!(
            runtime
                .state
                .workspace_draft
                .import_identifier
                .text
                .is_empty()
        );
        let (x, y) = runtime.find("workspace-import-source-None").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("workspace-research-kit-control").is_none());

        let mut narrow_state = State::default();
        narrow_state.start_workspace_creation();
        narrow_state.workspace_draft.import_source = ImportSource::ResearchKit;
        let mut narrow = Runtime::new(
            narrow_state,
            crate::view,
            (800.0, 640.0),
            Env::new(true, 1.0),
        );
        narrow.frame(0.0);
        let (row, _) = narrow
            .presented("workspace-import-source-Research Kit")
            .unwrap();
        let (control, _) = narrow.presented("workspace-research-kit-control").unwrap();
        let (radio, _) = narrow
            .presented("workspace-import-source-radio-Research Kit")
            .unwrap();
        assert!(control[0] >= row[0]);
        assert!(control[0] + control[2] < radio[0]);
        assert!(radio[0] + radio[2] <= row[0] + row[2]);
    }

    #[test]
    fn manual_surfaces_keep_short_draft_ids_and_required_definitions() {
        let mut draft = WorkspaceDraft {
            name: TextEdit::new("Example Workspace"),
            directory: TextEdit::new(
                std::env::temp_dir()
                    .join("example-workspace")
                    .to_string_lossy(),
            ),
            ..Default::default()
        };
        draft.open_surface_dialog(SurfaceScope::InScope);
        draft.surface_value = TextEdit::new("example repository");
        draft.add_surface();
        assert_eq!(draft.surfaces[0].id, "M1");
        draft.open_surface_dialog(SurfaceScope::InScope);
        draft.surface_kind = SurfaceKind::Other;
        draft.surface_value = TextEdit::new("src/parser");
        draft.surface_type_id = TextEdit::new("code.module");
        draft.surface_locator_kind = TextEdit::new("repository_path");
        draft.surface_description = TextEdit::new("Example parser module.");
        draft.add_surface();
        let request = crate::workspaces::request_from_draft(&draft).unwrap();
        assert_eq!(request.surfaces[1].id, "M2");
        assert_eq!(
            request.surfaces[1].definition.as_ref().unwrap().description,
            "Example parser module."
        );
    }

    #[test]
    fn imported_draft_opens_general_with_model_surfaces_and_rules() {
        use beale_contracts::v1::{
            SurfaceDefinition, SurfaceLocator, SurfaceScope as WireScope, WorkspaceImportResult,
            WorkspaceSurfaceInput,
        };
        let mut draft = WorkspaceDraft {
            import_source: ImportSource::CustomInstructions,
            ..WorkspaceDraft::default()
        };
        draft
            .apply_import(WorkspaceImportResult {
                name: "Example Workspace".to_owned(),
                guidance: "Follow authorized scope.".to_owned(),
                surfaces: vec![WorkspaceSurfaceInput {
                    id: "draft-domain".to_owned(),
                    definition: Some(SurfaceDefinition {
                        research_question: None,
                        type_id: "domain".to_owned(),
                        name: "Example domain".to_owned(),
                        locator: Some(SurfaceLocator {
                            kind: "domain".to_owned(),
                            value: "example.test".to_owned(),
                        }),
                        scope: WireScope::InScope as i32,
                        description: "Synthetic test scope.".to_owned(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                rules: vec!["Stay within scope.".to_owned()],
                research_kit_id: String::new(),
                source_identifier: String::new(),
                source_policy: String::new(),
                logo_rgba: Vec::new(),
            })
            .unwrap();
        assert_eq!(draft.name.text, "Example Workspace");
        assert!(draft.directory.text.is_empty());
        assert_eq!(draft.surfaces[0].created_by, SurfaceCreator::Agent);
        assert_eq!(draft.surfaces[0].id, "draft-domain");
        assert_eq!(
            draft.surfaces[0].definition.as_ref().unwrap().description,
            "Synthetic test scope."
        );
        draft.directory = TextEdit::new(
            std::env::temp_dir()
                .join("example-workspace")
                .to_string_lossy(),
        );
        let request = crate::workspaces::request_from_draft(&draft).unwrap();
        assert_eq!(
            request.surfaces[0].definition.as_ref().unwrap().scope_state,
            beale_contracts::v1::SurfaceScopeState::Candidate as i32
        );
        assert_eq!(draft.rules, ["Stay within scope."]);
        assert!(draft.validate_tab(CreationTab::Surfaces).is_none());
    }

    #[test]
    fn home_paths_are_compact_only_for_display() {
        let Some(home) = home_directory() else { return };
        let path = home.join("example-workspace");
        assert_eq!(
            display_directory(&path.to_string_lossy()),
            "~/example-workspace"
        );
        if cfg!(windows) {
            assert_eq!(
                display_directory(&format!(r"\\?\{}", path.to_string_lossy())),
                "~/example-workspace"
            );
        }
        let mut draft = WorkspaceDraft::default();
        draft.open_basic_dialog(BasicEdit::Directory);
        draft.basic_dialog_value = TextEdit::new("~/example-workspace");
        draft.apply_basic_dialog();
        assert_eq!(std::path::Path::new(&draft.directory.text), path);
        assert!(draft.basic_dialog.is_none());
    }
}
