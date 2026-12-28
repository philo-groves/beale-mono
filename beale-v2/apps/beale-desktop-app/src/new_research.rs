use crate::design::FadeText;
use beale_contracts::v1::{
    AuthMethod, GoalStatus, ReasoningEffort, SessionRole, SessionStreamKind, SessionToolSummary,
};
use rune::{
    Align, Color, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, Transition, Tx, auto_grow, col,
    el, icon, row, text, text_input,
};
use rune_kit::{Markdown, MarkdownStyle};

use crate::{
    Provider, SelectionMenu, State, ThemeStyle, catalog_index, effective_model_method,
    icons::{
        ARROW_RIGHT, BRAIN, CAPACITY, CHECK, CHEVRON_DOWN, CHEVRON_RIGHT, CLOCK, HEXAGON_FILLED,
        STOP, TARGET, TERMINAL, WRENCH,
    },
    in_place_menu, input_history, load_tool_detail_page, start_session_turn, toggle_selection_menu,
    toggle_tool_detail, ui_font, update_session_swarm_limit,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ModelSelection {
    pub(crate) provider: Provider,
    pub(crate) method: AuthMethod,
    pub(crate) id: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SwarmConfiguration {
    #[default]
    None,
    Subagents,
    Oai948,
}

impl SwarmConfiguration {
    const ALL: [Self; 3] = [Self::None, Self::Subagents, Self::Oai948];

    fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Subagents => "subagents",
            Self::Oai948 => "oai_948",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Subagents => "Classic Subagents",
            Self::Oai948 => "OAI 948",
        }
    }
}

pub(crate) fn swarm_enabled(state: &State) -> bool {
    let Some(workspace) = state.selected_research_workspace() else {
        return false;
    };
    state.features.iter().any(|feature| {
        feature.id == beale_contracts::swarm::FEATURE_ID
            && feature.enabled
            && (feature.all_workspaces
                || feature.workspace_ids.iter().any(|id| id == &workspace.id))
    })
}

pub(crate) fn subagents_selected(state: &State) -> bool {
    swarm_enabled(state) && state.new_research_swarm != SwarmConfiguration::None
}

pub(crate) fn swarm_menu_items(state: &State) -> Vec<in_place_menu::MenuItem> {
    if !swarm_enabled(state) {
        return Vec::new();
    }
    SwarmConfiguration::ALL
        .into_iter()
        .map(|configuration| in_place_menu::MenuItem {
            value: configuration.key().to_owned(),
            label: configuration.label().to_owned(),
            detail: None,
            selected: state.new_research_swarm == configuration,
        })
        .collect()
}

pub(crate) fn select_swarm_configuration(state: &mut State, value: &str) {
    if !swarm_enabled(state) {
        return;
    }
    if let Some(configuration) = SwarmConfiguration::ALL
        .into_iter()
        .find(|configuration| configuration.key() == value)
    {
        state.new_research_swarm = configuration;
        if configuration == SwarmConfiguration::None {
            state.new_research_capacity_open = false;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ComputePurpose {
    Agent,
    Lead,
    Discovery,
    Validation,
}

impl ComputePurpose {
    const ALL: [Self; 4] = [Self::Agent, Self::Lead, Self::Discovery, Self::Validation];

    fn visible(state: &State) -> &'static [Self] {
        if subagents_selected(state) {
            &[Self::Lead, Self::Discovery, Self::Validation]
        } else {
            &[Self::Agent]
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Agent => 0,
            Self::Lead => 1,
            Self::Discovery => 2,
            Self::Validation => 3,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Agent => "Agent Compute",
            Self::Lead => "Lead / Orchestrator Compute",
            Self::Discovery => "Discovery Compute",
            Self::Validation => "Validation Compute",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Agent => "new-research-agent-compute",
            Self::Lead => "new-research-lead-compute",
            Self::Discovery => "new-research-discovery-compute",
            Self::Validation => "new-research-validation-compute",
        }
    }
}

fn available_compute_clusters(
    state: &State,
) -> impl Iterator<Item = &crate::hive_inventory::Cluster> {
    let workspace = state.selected_research_workspace();
    state
        .fleet
        .inventory_view
        .inventory
        .clusters
        .iter()
        .filter(move |cluster| {
            workspace.is_some_and(|workspace| {
                cluster.workspace_scope.all_workspaces
                    || cluster
                        .workspace_scope
                        .workspace_ids
                        .contains(&workspace.id)
            })
        })
}

fn selected_compute_cluster(
    state: &State,
    purpose: ComputePurpose,
) -> Option<&crate::hive_inventory::Cluster> {
    let id = state.new_research_compute[purpose.index()]?;
    available_compute_clusters(state).find(|cluster| cluster.id == id)
}

pub(crate) fn reconcile_compute_selections(state: &mut State) {
    for purpose in ComputePurpose::ALL {
        state.new_research_compute[purpose.index()] =
            selected_compute_cluster(state, purpose).map(|cluster| cluster.id);
    }
}

pub(crate) fn compute_menu_items(
    state: &State,
    purpose: ComputePurpose,
) -> Vec<in_place_menu::MenuItem> {
    let selected = selected_compute_cluster(state, purpose).map(|cluster| cluster.id);
    std::iter::once(in_place_menu::MenuItem {
        value: String::new(),
        label: crate::hive_inventory::LOCAL_ONLY.into(),
        detail: None,
        selected: selected.is_none(),
    })
    .chain(
        available_compute_clusters(state).map(|cluster| in_place_menu::MenuItem {
            value: cluster.id.to_string(),
            label: cluster.name.clone(),
            detail: None,
            selected: selected == Some(cluster.id),
        }),
    )
    .collect()
}

pub(crate) fn select_compute_cluster(state: &mut State, purpose: ComputePurpose, value: &str) {
    reconcile_compute_selections(state);
    if value.is_empty() {
        state.new_research_compute[purpose.index()] = None;
    } else if let Ok(id) = uuid::Uuid::parse_str(value)
        && available_compute_clusters(state).any(|cluster| cluster.id == id)
    {
        state.new_research_compute[purpose.index()] = Some(id);
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Effort {
    Off,
    Minimal,
    Low,
    Medium,
    #[default]
    High,
    XHigh,
    Max,
}

impl Effort {
    const ALL: [Self; 7] = [
        Self::Off,
        Self::Minimal,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::XHigh,
        Self::Max,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Minimal => "Minimal",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::XHigh => "XHigh",
            Self::Max => "Max",
        }
    }

    pub(crate) fn wire(self) -> ReasoningEffort {
        match self {
            Self::Off => ReasoningEffort::None,
            Self::Minimal => ReasoningEffort::Minimal,
            Self::Low => ReasoningEffort::Low,
            Self::Medium => ReasoningEffort::Medium,
            Self::High => ReasoningEffort::High,
            Self::XHigh => ReasoningEffort::Xhigh,
            Self::Max => ReasoningEffort::Max,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum MenuSection {
    Provider,
    #[default]
    Model,
    Effort,
}

#[derive(Default)]
pub(crate) struct ModelMenuNavigation {
    pub(crate) section: MenuSection,
    cursor: usize,
    reveal_pending: bool,
}

struct ModelChoice {
    selection: ModelSelection,
    name: String,
    provider_default: bool,
}

struct MenuOption {
    label: String,
    selected: bool,
    choice: MenuChoice,
}

enum MenuChoice {
    Model(ModelSelection),
    Effort(Effort),
    RetryModels(Provider, AuthMethod),
    LoadingModels,
}

fn choices(state: &State) -> Vec<ModelChoice> {
    let mut choices: Vec<ModelChoice> = Provider::ALL
        .into_iter()
        .filter_map(|provider| {
            let status = &state.auth_status[provider.index()];
            let method = effective_model_method(status);
            let index = catalog_index(provider, method);
            if provider == Provider::OpenAi
                && state.model_catalog_research_modes[index]
                    .is_some_and(|mode| mode != state.model_research_mode())
            {
                return None;
            }
            let configured = match method {
                AuthMethod::Subscription => status.subscription,
                AuthMethod::ApiKey => status.api_key,
                _ => false,
            };
            configured
                .then(|| state.model_catalogs[catalog_index(provider, method)].as_ref())
                .flatten()
                .map(|catalog| (provider, method, catalog))
        })
        .flat_map(|(provider, method, catalog)| {
            catalog.models.iter().map(move |model| ModelChoice {
                selection: ModelSelection {
                    provider,
                    method,
                    id: model.id.clone(),
                },
                name: model.name.clone(),
                provider_default: model.id == catalog.lead,
            })
        })
        .collect();
    for provider in state
        .custom_providers
        .iter()
        .filter(|provider| provider.api_key_configured)
    {
        for model in &provider.models {
            choices.push(ModelChoice {
                selection: ModelSelection {
                    provider: Provider::Custom,
                    method: AuthMethod::ApiKey,
                    id: format!("{}::{}", provider.id, model.id),
                },
                name: model.display_name.clone(),
                provider_default: model.id == provider.lead_model,
            });
        }
    }
    choices
}

pub(crate) fn available_models(state: &State) -> Vec<(ModelSelection, String)> {
    choices(state)
        .into_iter()
        .map(|choice| (choice.selection, choice.name))
        .collect()
}

pub(crate) struct ModelGroup {
    pub(crate) provider: ModelSelection,
    pub(crate) label: String,
    pub(crate) models: Vec<(ModelSelection, String)>,
}

pub(crate) fn model_groups(state: &State) -> Vec<ModelGroup> {
    let mut groups: Vec<ModelGroup> = Vec::new();
    for choice in choices(state) {
        if let Some(group) = groups
            .iter_mut()
            .find(|group| same_model_provider(&group.provider, &choice.selection))
        {
            group.models.push((choice.selection, choice.name));
        } else {
            groups.push(ModelGroup {
                label: provider_label(state, &choice.selection).to_owned(),
                provider: choice.selection.clone(),
                models: vec![(choice.selection, choice.name)],
            });
        }
    }
    groups
}

fn has_configured_provider(state: &State) -> bool {
    state
        .auth_status
        .iter()
        .any(|status| status.subscription || status.api_key)
        || state
            .custom_providers
            .iter()
            .any(|provider| provider.api_key_configured)
}

fn custom_provider_id(selection: &ModelSelection) -> Option<&str> {
    (selection.provider == Provider::Custom)
        .then(|| selection.id.split_once("::").map(|(id, _)| id))
        .flatten()
}

fn provider_label<'a>(state: &'a State, selection: &ModelSelection) -> &'a str {
    if let Some(id) = custom_provider_id(selection) {
        state
            .custom_providers
            .iter()
            .find(|provider| provider.id == id)
            .map_or("Custom", |provider| provider.name.as_str())
    } else {
        selection.provider.name()
    }
}

fn selected<'a>(state: &State, choices: &'a [ModelChoice]) -> Option<&'a ModelChoice> {
    match &state.new_research_model {
        Some(selection) => choices.iter().find(|choice| &choice.selection == selection),
        None => default_choice(state, choices),
    }
}

fn default_choice<'a>(state: &State, choices: &'a [ModelChoice]) -> Option<&'a ModelChoice> {
    if let Some(provider) = state.lead_provider
        && provider != Provider::Custom
        && {
            let status = &state.auth_status[provider.index()];
            status.subscription || status.api_key
        }
        && !choices
            .iter()
            .any(|choice| choice.selection.provider == provider)
    {
        return None;
    }
    state
        .lead_provider
        .and_then(|provider| {
            choices
                .iter()
                .find(|choice| {
                    choice.selection.provider == provider
                        && choice.provider_default
                        && (provider != Provider::Custom
                            || custom_provider_id(&choice.selection)
                                == Some(state.lead_custom_provider_id.as_str()))
                })
                .or_else(|| {
                    choices.iter().find(|choice| {
                        choice.selection.provider == provider
                            && (provider != Provider::Custom
                                || custom_provider_id(&choice.selection)
                                    == Some(state.lead_custom_provider_id.as_str()))
                    })
                })
        })
        .or_else(|| choices.iter().find(|choice| choice.provider_default))
        .or_else(|| choices.first())
}

pub(crate) fn default_model(state: &State) -> Option<ModelSelection> {
    let choices = choices(state);
    default_choice(state, &choices).map(|choice| choice.selection.clone())
}

pub(crate) fn selected_model(state: &State) -> Option<ModelSelection> {
    let choices = choices(state);
    selected(state, &choices).map(|choice| choice.selection.clone())
}

fn provider_options(
    state: &State,
    choices: &[ModelChoice],
    selected: Option<&ModelSelection>,
) -> Vec<MenuOption> {
    let mut options: Vec<_> = Provider::ALL
        .into_iter()
        .filter_map(|provider| {
            let available = choices
                .iter()
                .find(|choice| choice.selection.provider == provider && choice.provider_default)
                .or_else(|| {
                    choices
                        .iter()
                        .find(|choice| choice.selection.provider == provider)
                })
                .map(|choice| MenuOption {
                    label: provider.name().to_owned(),
                    selected: selected.is_some_and(|selection| selection.provider == provider),
                    choice: MenuChoice::Model(choice.selection.clone()),
                });
            if available.is_some() {
                return available;
            }
            let status = &state.auth_status[provider.index()];
            let method = effective_model_method(status);
            let configured = match method {
                AuthMethod::Subscription => status.subscription,
                AuthMethod::ApiKey => status.api_key,
                _ => false,
            };
            configured.then(|| {
                let loading = state.model_loading[catalog_index(provider, method)];
                MenuOption {
                    label: format!(
                        "{} · {}",
                        provider.name(),
                        if loading {
                            "Loading models…"
                        } else {
                            "Retry models"
                        }
                    ),
                    selected: false,
                    choice: if loading {
                        MenuChoice::LoadingModels
                    } else {
                        MenuChoice::RetryModels(provider, method)
                    },
                }
            })
        })
        .collect();
    for provider in state.custom_providers.iter() {
        if let Some(choice) = choices.iter().find(|choice| {
            choice.selection.provider == Provider::Custom
                && custom_provider_id(&choice.selection) == Some(provider.id.as_str())
                && choice.provider_default
        }) {
            options.push(MenuOption {
                label: provider.name.clone(),
                selected: selected.is_some_and(|selection| {
                    custom_provider_id(selection) == Some(provider.id.as_str())
                }),
                choice: MenuChoice::Model(choice.selection.clone()),
            });
        }
    }
    options
}

pub(crate) fn same_model_provider(first: &ModelSelection, second: &ModelSelection) -> bool {
    first.provider == second.provider
        && first.method == second.method
        && custom_provider_id(first) == custom_provider_id(second)
}

fn model_options(
    choices: Vec<ModelChoice>,
    provider: Option<&ModelSelection>,
    is_selected: impl Fn(&ModelSelection) -> bool,
) -> Vec<MenuOption> {
    choices
        .into_iter()
        .filter(|choice| {
            provider.is_some_and(|model| same_model_provider(&choice.selection, model))
        })
        .map(|choice| MenuOption {
            label: choice.name,
            selected: is_selected(&choice.selection),
            choice: MenuChoice::Model(choice.selection),
        })
        .collect()
}

fn options(state: &State, section: MenuSection) -> Vec<MenuOption> {
    let choices = choices(state);
    let selected = selected(state, &choices).map(|choice| choice.selection.clone());
    match section {
        MenuSection::Provider => provider_options(state, &choices, selected.as_ref()),
        MenuSection::Model => model_options(choices, selected.as_ref(), |model| {
            selected.as_ref() == Some(model)
        }),
        MenuSection::Effort => Effort::ALL
            .into_iter()
            .map(|effort| MenuOption {
                label: effort.label().to_owned(),
                selected: state.new_research_effort == effort,
                choice: MenuChoice::Effort(effort),
            })
            .collect(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModelMenuTarget {
    Composer,
}

impl ModelMenuTarget {
    fn prefix(self) -> &'static str {
        match self {
            Self::Composer => "composer",
        }
    }

    fn navigation(self, state: &State) -> Option<&ModelMenuNavigation> {
        match self {
            Self::Composer => state
                .composer_menu_open
                .then_some(&state.composer_menu_navigation),
        }
    }

    fn navigation_mut(self, state: &mut State) -> Option<&mut ModelMenuNavigation> {
        match self {
            Self::Composer => state
                .composer_menu_open
                .then_some(&mut state.composer_menu_navigation),
        }
    }

    fn options(self, state: &State, section: MenuSection) -> Vec<MenuOption> {
        match self {
            Self::Composer => options(state, section),
        }
    }

    fn close(self, state: &mut State) {
        match self {
            Self::Composer => state.composer_menu_open = false,
        }
    }

    fn set_cursor(self, state: &mut State, cursor: usize, reveal: bool) {
        if let Some(menu) = self.navigation_mut(state) {
            menu.cursor = cursor;
            menu.reveal_pending |= reveal;
        }
    }

    fn reset_cursor(self, state: &mut State, section: MenuSection) {
        let cursor = self
            .options(state, section)
            .iter()
            .position(|option| option.selected)
            .unwrap_or(0);
        self.set_cursor(state, cursor, true);
    }

    fn set_section(self, state: &mut State, section: MenuSection) {
        if let Some(menu) = self.navigation_mut(state)
            && menu.section != section
        {
            menu.section = section;
            self.reset_cursor(state, section);
        }
    }

    fn select(self, state: &mut State, index: usize) {
        let Some(section) = self.navigation(state).map(|menu| menu.section) else {
            return;
        };
        let Some(option) = self.options(state, section).into_iter().nth(index) else {
            return;
        };
        match option.choice {
            MenuChoice::Model(selection) => {
                state.new_research_model = Some(selection.clone());
            }
            MenuChoice::Effort(effort) => state.new_research_effort = effort,
            MenuChoice::RetryModels(provider, method) => {
                crate::start_model_list(state, provider, method);
            }
            MenuChoice::LoadingModels => return,
        }
        self.close(state);
    }

    fn key(self, state: &mut State, event: &KeyEvent) -> bool {
        let Some(menu) = self.navigation(state) else {
            return false;
        };
        let section = menu.section;
        let count = self.options(state, section).len();
        let cursor = menu.cursor.min(count.saturating_sub(1));
        match event.key {
            Key::Escape => self.close(state),
            Key::Left => self.set_section(
                state,
                match section {
                    MenuSection::Provider | MenuSection::Model => MenuSection::Provider,
                    MenuSection::Effort => MenuSection::Model,
                },
            ),
            Key::Right => self.set_section(
                state,
                match section {
                    MenuSection::Provider => MenuSection::Model,
                    MenuSection::Model | MenuSection::Effort => MenuSection::Effort,
                },
            ),
            Key::Down if count > 0 => self.set_cursor(state, (cursor + 1) % count, true),
            Key::Up if count > 0 => self.set_cursor(state, (cursor + count - 1) % count, true),
            Key::Home => self.set_cursor(state, 0, true),
            Key::End if count > 0 => self.set_cursor(state, count - 1, true),
            Key::Enter if count > 0 => self.select(state, cursor),
            _ => return false,
        }
        true
    }
}

pub(crate) fn toggle_menu(state: &mut State) {
    if state.composer_menu_open {
        ModelMenuTarget::Composer.close(state);
        return;
    }
    if choices(state).is_empty() && !has_configured_provider(state) {
        return;
    }
    state.selection_menu = None;
    state.composer_menu_open = true;
    state.session_swarm_limit_open = false;
    state.new_research_capacity_open = false;
    state.new_research_time_left_open = false;
    let section = if selected_model(state).is_none() {
        MenuSection::Provider
    } else {
        MenuSection::Model
    };
    state.composer_menu_navigation.section = section;
    ModelMenuTarget::Composer.reset_cursor(state, section);
}

pub(crate) fn menu_key(state: &mut State, event: &KeyEvent, _: &mut Tx) -> bool {
    ModelMenuTarget::Composer.key(state, event)
}

fn section_row(
    target: ModelMenuTarget,
    section: MenuSection,
    label: &'static str,
    value: String,
    active: bool,
    theme: ThemeStyle<'_>,
) -> El {
    let mut section_row = row()
        .key(format!(
            "{}-menu-{}",
            target.prefix(),
            match section {
                MenuSection::Provider => "provider",
                MenuSection::Model => "model",
                MenuSection::Effort => "effort",
            }
        ))
        .role("menuitem")
        .label(label)
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .gap(8.0)
        .radius(7.0)
        .fill(if active {
            theme.color("#383838")
        } else {
            Color::TRANSPARENT
        })
        .hover(theme.color("#424242"))
        .on_hover(move |state: &mut State| target.set_section(state, section))
        .on_press(move |state: &mut State| target.set_section(state, section));
    section_row = section_row
        .child(
            text(label)
                .w(68.0)
                .font(ui_font(13.5, 450.0))
                .color(theme.color("#b8b8b8")),
        )
        .child(
            text(value)
                .grow(1.0)
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(13.5, 450.0))
                .color(theme.color("#eeeeee")),
        );
    if target == ModelMenuTarget::Composer {
        section_row = section_row.child(icon(&CHEVRON_RIGHT, 13.0).color(theme.color("#969696")));
    }
    section_row
}

pub(crate) fn model_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    render_model_menu(state, ModelMenuTarget::Composer, theme)
}

fn render_model_menu(state: &State, target: ModelMenuTarget, theme: ThemeStyle<'_>) -> El {
    let prefix = target.prefix();

    let navigation = target.navigation(state).expect("menu is open");
    let choices = choices(state);
    let (provider_name, model_name, multiple_models) = {
        let selected = selected(state, &choices);
        let provider_name = selected.map_or_else(
            || state.lead_provider.map_or("None", Provider::name),
            |choice| provider_label(state, &choice.selection),
        );
        let model_name = selected.map_or("None", |choice| choice.name.as_str());
        (provider_name, model_name.to_owned(), false)
    };
    let mut main = col()
        .key(format!("{prefix}-model-main"))
        .role("menu")
        .label("Lead model settings")
        .w(250.0)
        .padding(8.0)
        .gap(2.0)
        .child(section_row(
            target,
            MenuSection::Provider,
            "Provider",
            provider_name.to_owned(),
            navigation.section == MenuSection::Provider,
            theme,
        ))
        .child(section_row(
            target,
            MenuSection::Model,
            "Model",
            model_name,
            navigation.section == MenuSection::Model,
            theme,
        ));
    {
        main = main.child(section_row(
            target,
            MenuSection::Effort,
            "Effort",
            state.new_research_effort.label().to_owned(),
            navigation.section == MenuSection::Effort,
            theme,
        ));
    }
    let main =
        in_place_menu::popup_surface(main, crate::content_surface_background(&state.appearance))
            .border(1.0, theme.color("#3a3a3a"));
    let options = target.options(state, navigation.section);
    let menu_height = { 300.0 };
    let height = (options.len() as f32 * 36.0 + 12.0).min(menu_height);
    let mut list = col().w_full().gap(2.0);

    let role = if multiple_models && navigation.section == MenuSection::Model {
        "menuitemcheckbox"
    } else {
        "menuitemradio"
    };
    for (index, option) in options.into_iter().enumerate() {
        list = list.child(
            row()
                .key(format!("{prefix}-menu-option-{index}"))
                .role(role)
                .checked(option.selected)
                .label(option.label.clone())
                .w_full()
                .h(34.0)
                .px(10.0)
                .center_y()
                .gap(6.0)
                .radius(7.0)
                .fill(if index == navigation.cursor {
                    theme.color("#383838")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#424242"))
                .on_hover(move |state: &mut State| target.set_cursor(state, index, false))
                .on_press(move |state: &mut State| target.select(state, index))
                .child(
                    text(option.label)
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .font(ui_font(13.5, if option.selected { 550.0 } else { 400.0 }))
                        .color(theme.color("#eeeeee")),
                )
                .child(if option.selected {
                    icon(&CHECK, 14.0).color(theme.color("#c8c8c8"))
                } else {
                    el().size(14.0, 14.0)
                }),
        );
    }
    let submenu = in_place_menu::popup_surface(
        col()
            .key(format!("{prefix}-model-submenu"))
            .role("menu")
            .label(match navigation.section {
                MenuSection::Provider => "Provider options",
                MenuSection::Model => "Model options",
                MenuSection::Effort => "Effort options",
            })
            .w(230.0)
            .h(height)
            .min_h(0.0)
            .padding(6.0)
            .child(
                col()
                    .key(format!("{prefix}-model-options-scroll"))
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(list),
            ),
        crate::content_surface_background(&state.appearance),
    )
    .border(1.0, theme.color("#3a3a3a"));
    let (anchor, side, align, gap) = {
        (
            "new-research-model-control".to_owned(),
            Side::Top,
            Align::Start,
            6.0,
        )
    };
    let menu = row()
        .key(format!("{prefix}-model-menu"))
        .w(486.0)
        .h(menu_height)
        .min_h(0.0)
        .gap(6.0)
        .anchored_fit(anchor, side, align, gap)
        .modal(true, move |state: &mut State| target.close(state))
        .on_layout_tx(move |state: &mut State, _, tx| {
            if let Some(navigation) = target.navigation_mut(state)
                && std::mem::take(&mut navigation.reveal_pending)
            {
                tx.scroll_into_view_in(
                    format!("{prefix}-model-options-scroll"),
                    format!("{prefix}-menu-option-{}", navigation.cursor),
                );
            }
        });
    menu.child(main.self_end()).child(submenu.self_end())
}

fn is_web_link(destination: &str) -> bool {
    reqwest::Url::parse(destination)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
}

pub(crate) fn transcript_markdown(
    content: String,
    theme: ThemeStyle<'_>,
    streaming: bool,
    muted: bool,
) -> El {
    transcript_markdown_sized(content, theme, streaming, muted, false)
}

fn transcript_markdown_sized(
    content: String,
    theme: ThemeStyle<'_>,
    streaming: bool,
    muted: bool,
    compact: bool,
) -> El {
    let body = ui_font(if muted || compact { 13.0 } else { 14.0 }, 400.0);
    let heading_weight = if muted { 400.0 } else { 600.0 };
    let mut style = MarkdownStyle::neutral(theme.is_dark())
        .text(theme.color(if muted { "#969696" } else { "#eeeeee" }))
        .muted(theme.color("#969696"))
        .link(if matches!(theme.name(), "Light" | "Dark") {
            theme.accent()
        } else {
            theme.color(if theme.is_dark() {
                "#a9c7eb"
            } else {
                "#355f96"
            })
        })
        .inline_code_bg(theme.color("#303030"))
        .code_block(theme.color("#191919"), theme.color("#323232"))
        .rule(theme.color("#323232"))
        .quote_rule(theme.color("#777777"))
        .body_font(body)
        .heading_font(
            1,
            ui_font(
                if muted {
                    16.0
                } else if compact {
                    17.0
                } else {
                    20.0
                },
                heading_weight,
            ),
        )
        .heading_font(
            2,
            ui_font(if muted || compact { 15.0 } else { 18.0 }, heading_weight),
        )
        .heading_font(
            3,
            ui_font(if muted || compact { 14.0 } else { 16.0 }, heading_weight),
        )
        .code_block_font(ui_font(if compact { 12.0 } else { 13.0 }, 400.0).mono());
    if muted {
        style = style.strong_weight(400.0);
    }
    Markdown::new(content)
        .streaming(streaming)
        .selectable(true)
        .on_link_tx(|_: &mut State, destination, tx| {
            if is_web_link(destination) {
                let _ = tx.open_url(destination);
            }
        })
        .render(&style)
}

fn new_research_setup(state: &State, theme: ThemeStyle<'_>, _available_width: f32) -> El {
    let workspace_name = state
        .selected_research_workspace()
        .map_or("Select Workspace", |workspace| workspace.name.as_str());
    let mut workspace = row()
        .key("new-research-heading-workspace-control")
        .role("button")
        .label(format!("Choose workspace: {workspace_name}"))
        .help(workspace_name)
        .min_w(0.0)
        .center_y()
        .gap(6.0)
        .hover_group()
        .child(
            text(workspace_name)
                .min_w(0.0)
                .fade_truncate()
                .font(crate::view_title_font())
                .color(theme.color("#eeeeee"))
                .group_color(theme.color("#aaaaaa")),
        )
        .child(
            icon(&CHEVRON_DOWN, 15.0)
                .key("new-research-heading-workspace-chevron")
                .color(theme.color("#969696")),
        );
    if !state.workspaces.is_empty() {
        workspace = workspace.on_press(|state: &mut State| {
            toggle_selection_menu(state, SelectionMenu::ResearchWorkspaceHeading)
        });
    }
    let heading = row()
        .key("new-research-workspace-heading")
        .w_full()
        .min_w(0.0)
        .justify_center()
        .center_y()
        .gap(8.0)
        .child(
            text("Research the security of")
                .key("new-research-heading-prompt")
                .role("heading")
                .font(crate::view_title_font())
                .color(theme.color("#eeeeee")),
        )
        .child(workspace);
    let swarm_available = swarm_enabled(state);
    let swarm_label = if swarm_available {
        state.new_research_swarm.label()
    } else {
        "Feature Disabled"
    };
    let swarm_selection = crate::selection_button(
        swarm_label,
        state.selection_menu == Some(SelectionMenu::ResearchSwarm),
        |state| toggle_selection_menu(state, SelectionMenu::ResearchSwarm),
        theme,
    )
    .key("new-research-swarm-control")
    .role("button")
    .label(format!("Swarm: {swarm_label}"))
    .disabled(!swarm_available)
    .opacity(if swarm_available { 1.0 } else { 0.5 });
    let swarm_row = crate::workspace_creation::row_with_control(
        "Swarm",
        "Choose a configuration for agents in this workspace.",
        swarm_selection,
        theme,
    )
    .key("new-research-swarm-row");
    let compute_rows = ComputePurpose::visible(state)
        .iter()
        .copied()
        .map(|purpose| {
            let menu = SelectionMenu::ResearchCompute(purpose);
            let name = selected_compute_cluster(state, purpose)
                .map_or(crate::hive_inventory::LOCAL_ONLY, |cluster| {
                    cluster.name.as_str()
                });
            let selection = crate::selection_button(
                name,
                state.selection_menu == Some(menu),
                move |state| toggle_selection_menu(state, menu),
                theme,
            )
            .key(purpose.key())
            .role("button")
            .label(format!("{}: {name}", purpose.label()));
            crate::workspace_creation::row_with_control(
                purpose.label(),
                "Choose a cluster available to the selected workspace.",
                selection,
                theme,
            )
            .key(format!("{}-row", purpose.key()))
        });
    let phase_row = (swarm_available && state.new_research_swarm == SwarmConfiguration::Oai948)
        .then(|| {
            crate::workspace_creation::row_with_control(
                "Phase",
                "One phase per session. Coverage and evidence resume with this session.",
                crate::selection_button(
                    "Find Audit Targets",
                    state.selection_menu == Some(SelectionMenu::ResearchPhase),
                    |state| toggle_selection_menu(state, SelectionMenu::ResearchPhase),
                    theme,
                )
                .key("new-research-phase-control")
                .role("button")
                .label("Phase: Find Audit Targets"),
                theme,
            )
            .key("new-research-phase-row")
        });
    let compute = crate::settings_form_card(
        std::iter::once(swarm_row)
            .chain(phase_row)
            .chain(compute_rows),
        theme,
    )
    .key("new-research-compute")
    .max_w(640.0)
    .self_center();
    let mut content = col()
        .key("new-research-setup")
        .w_full()
        .max_w(750.0)
        .self_center()
        .gap(28.0)
        .px(20.0)
        .child(heading)
        .child(compute);
    if let Some(error) = crate::hive_inventory_view::load_error(state, theme) {
        content = content.child(error);
    }

    col()
        .key("new-research-setup-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().w_full().min_h(0.0).py(28.0).child(content))
}

pub(crate) fn transcript_message(
    key: String,
    content: String,
    user: bool,
    streaming: bool,
    theme: ThemeStyle<'_>,
) -> El {
    transcript_message_sized(key, content, user, streaming, theme, false, None)
}

pub(crate) fn transcript_message_compact(
    key: String,
    content: String,
    user: bool,
    streaming: bool,
    theme: ThemeStyle<'_>,
) -> El {
    transcript_message_sized(key, content, user, streaming, theme, true, None)
}

pub(crate) fn message_time_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(u64::MAX as u128) as u64
        })
}

struct SentMessageMetadata {
    at_ms: u64,
    footer_visible: bool,
}

fn footer_visible(state: &State, key: &str) -> bool {
    state.session_message_hovered.as_deref() == Some(key)
        || state.session_message_footer_focused.as_deref() == Some(key)
}

fn message_hover(message: El, footer_key: String) -> El {
    message
        .hover_group()
        .on_hover_change(move |state: &mut State, inside, _| {
            if inside {
                state.session_message_hovered = Some(footer_key.clone());
            } else if state.session_message_hovered.as_deref() == Some(footer_key.as_str()) {
                state.session_message_hovered = None;
            }
        })
}

fn sent_session_message(
    key: String,
    content: String,
    at_ms: u64,
    theme: ThemeStyle<'_>,
    state: &State,
) -> El {
    let footer_visible = footer_visible(state, &format!("{key}-footer"));
    transcript_message_sized(
        key,
        content,
        true,
        false,
        theme,
        false,
        Some(SentMessageMetadata {
            at_ms,
            footer_visible,
        }),
    )
}

fn response_time(at_ms: u64) -> Option<String> {
    use chrono::Timelike;
    if at_ms == 0 {
        return None;
    }
    let instant = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at_ms.try_into().ok()?)?;
    let local = instant.with_timezone(&chrono::Local);
    let hour = local.hour();
    Some(response_clock(hour, local.minute()))
}

fn response_clock(hour: u32, minute: u32) -> String {
    format!(
        "{}:{:02}{}",
        if hour.is_multiple_of(12) {
            12
        } else {
            hour % 12
        },
        minute,
        if hour < 12 { "a" } else { "p" }
    )
}

fn response_footer(
    key: String,
    content: String,
    at_ms: u64,
    visible: bool,
    theme: ThemeStyle<'_>,
) -> El {
    message_footer(key, content, at_ms, "Copy response", visible, theme).w_full()
}

pub(crate) fn response_with_footer(
    message: El,
    footer_key: String,
    content: String,
    at_ms: u64,
    state: &State,
    theme: ThemeStyle<'_>,
) -> El {
    message_hover(
        col()
            .w_full()
            .gap(10.0)
            .child(message)
            .child(response_footer(
                footer_key.clone(),
                content,
                at_ms,
                footer_visible(state, &footer_key),
                theme,
            )),
        footer_key,
    )
}

fn message_footer(
    key: String,
    content: String,
    at_ms: u64,
    copy_label: &'static str,
    visible: bool,
    theme: ThemeStyle<'_>,
) -> El {
    let copy_key = format!("{key}-copy");
    let time_key = format!("{key}-time");
    let cover_key = format!("{key}-cover");
    let focus_key = key.clone();
    let color = theme.color("#969696");
    row()
        .key(key)
        .center_y()
        .gap(6.0)
        .child(
            el().key(copy_key)
                .role("button")
                .focusable(true)
                .label(copy_label)
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .hover(theme.color("#303030"))
                .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(content.clone()))
                .on_focus_change(move |state: &mut State, focused, tx| {
                    if focused && tx.focus_visible() {
                        state.session_message_footer_focused = Some(focus_key.clone());
                    } else if state.session_message_footer_focused.as_deref()
                        == Some(focus_key.as_str())
                    {
                        state.session_message_footer_focused = None;
                    }
                })
                .child(icon(&crate::icons::COPY, 14.0).color(color)),
        )
        .children(response_time(at_ms).map(|time| {
            text(time)
                .key(time_key)
                .font(ui_font(14.0, 400.0))
                .color(color)
        }))
        // Cover hidden controls instead of dropping cached glyphs from the paint path.
        // Disabling occlusion keeps those glyphs painted underneath the cover.
        .children((!visible).then(|| {
            el().key(cover_key)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(theme.content_surface_background())
                .occludes(false)
                .transition(Transition::none())
                .inert()
        }))
}

fn transcript_message_sized(
    key: String,
    content: String,
    user: bool,
    streaming: bool,
    theme: ThemeStyle<'_>,
    compact: bool,
    sent: Option<SentMessageMetadata>,
) -> El {
    let footer = sent.as_ref().map(|sent| {
        message_footer(
            format!("{key}-footer"),
            content.clone(),
            sent.at_ms,
            "Copy message",
            sent.footer_visible,
            theme,
        )
        .self_end()
    });
    let message = if user {
        text(content)
            .key(format!("{key}-text"))
            .font(ui_font(if compact { 13.0 } else { 14.0 }, 400.0))
            .color(theme.color("#eeeeee"))
            .wrap()
            .selectable(true)
            .selection_color(rune_kit::Kit::neutral(theme.is_dark()).selection())
    } else {
        transcript_markdown_sized(content, theme, streaming, false, compact)
            .key(format!("{key}-markdown"))
    };
    if user {
        let mut bubble = col()
            .key(format!("{key}-bubble"))
            .max_w(if compact { 310.0 } else { 620.0 })
            .shrink()
            // Match the session composer shell plus its text input padding.
            .px(if compact { 11.0 } else { 14.0 })
            .py(if compact { 8.0 } else { 19.0 })
            .radius(if compact { 12.0 } else { 20.0 })
            .continuous_corners()
            .fill(Color::TRANSPARENT);
        if sent.is_some() {
            bubble = bubble.gap(10.0).py(16.0).child(
                text("You → Main Agent")
                    .key(format!("{key}-participants"))
                    .label("You to Main Agent")
                    .font(ui_font(14.0, 400.0))
                    .color(theme.color("#969696")),
            );
        }
        bubble = bubble.child(message);
        if !compact {
            bubble = bubble.border(1.0, theme.color("#2a2a2a"));
        }
        let message = if let Some(footer) = footer {
            message_hover(
                col()
                    .key(format!("{key}-content"))
                    .max_w(620.0)
                    .shrink()
                    .gap(10.0)
                    .child(bubble)
                    .child(footer),
                format!("{key}-footer"),
            )
        } else {
            bubble
        };
        row().key(key).w_full().child(el().grow(1.0)).child(message)
    } else {
        col().key(key).w_full().child(message)
    }
}

fn webfetch_input(tool: &SessionToolSummary) -> Option<(&'static str, &str)> {
    if !matches!(tool.name.as_str(), "webfetch" | "web_search" | "web_fetch") {
        return None;
    }
    let body = tool
        .summary
        .strip_prefix("Web ")
        .or_else(|| tool.summary.split_once(": Web ").map(|(_, body)| body))?;
    if let Some(query) = body
        .strip_prefix("search ")
        .filter(|value| !value.is_empty())
    {
        return Some(("webfetch.query", query));
    }
    if let Some(url) = body.strip_prefix("view ").filter(|value| !value.is_empty()) {
        return Some(("webfetch.url", url));
    }
    // Earlier sessions stored only "Web <value>" without the input mode.
    if body.starts_with("https://") || body.starts_with("http://") {
        Some(("webfetch.url", body))
    } else if !body.is_empty() && body != "request" {
        Some(("webfetch.query", body))
    } else {
        None
    }
}

fn summary_detail_value<'a>(summary: &'a str, prefix: &str) -> Option<&'a str> {
    summary
        .strip_prefix(prefix)
        .or_else(|| {
            summary
                .split_once(": ")
                .and_then(|(_, rest)| rest.strip_prefix(prefix))
        })
        .filter(|value| !value.is_empty())
}

fn swarm_tool_label(name: &str, active: bool) -> Option<&'static str> {
    let (present, past) = match name {
        "swarm_delegate" => ("Delegating agent", "Delegated agent"),
        "swarm_status" => ("Checking Swarm status", "Checked Swarm status"),
        "swarm_cancel" => ("Cancelling agent", "Cancelled agent"),
        "swarm_artifact_list" => ("Listing shared artifacts", "Listed shared artifacts"),
        "swarm_workspace_list" => ("Browsing workspace files", "Browsed workspace files"),
        "swarm_artifact_fetch" => ("Fetching shared artifact", "Fetched shared artifact"),
        "swarm_artifact_publish" => ("Publishing shared artifact", "Published shared artifact"),
        _ => return None,
    };
    Some(if active { present } else { past })
}

fn tool_series_kind(tool: &SessionToolSummary) -> Option<&str> {
    match tool.name.as_str() {
        "read" => Some("read"),
        "write" => Some("write"),
        "edit" => Some("edit"),
        "bash" | "sh" | "zsh" | "powershell" | "shell" => Some("command"),
        "webfetch" | "web_search" | "web_fetch" => webfetch_input(tool).map(|(kind, _)| kind),
        "surface_query" => Some("surface_query"),
        "surface_read" | "surface_get" | "surface_threat_model_get" => Some("surface_read"),
        "surface_save" | "surface_add" | "surface_edit" => Some("surface_save"),
        "surface_threat_model_edit" | "surface_threat_model_remove" => {
            Some("surface_threat_model_edit")
        }
        "findings_query" => Some("findings_query"),
        "findings_read" | "findings_history" => Some("findings_read"),
        "findings_create" => Some("findings_create"),
        "findings_update"
        | "findings_update_details"
        | "findings_update_candidate"
        | "findings_update_validation"
        | "findings_update_screening"
        | "findings_update_report" => Some("findings_update"),
        "findings_complete_state" => Some("findings_complete_state"),
        "findings_reject" => Some("findings_reject"),
        "agent_feedback" => Some("agent_feedback"),
        "goal_status" => Some("goal_status"),
        name if swarm_tool_label(name, true).is_some() => Some(name),
        _ => None,
    }
}

pub(crate) fn series_tool(tool: &SessionToolSummary) -> bool {
    tool_series_kind(tool).is_some()
}

fn tool_single_label(tool: &SessionToolSummary, active: bool) -> String {
    if let Some(label) = swarm_tool_label(&tool.name, active) {
        return label.to_owned();
    }
    if tool.name == "agent_feedback" {
        return if active {
            "Providing agent feedback"
        } else {
            "Provided agent feedback"
        }
        .to_owned();
    }
    if tool.name == "goal_status" {
        let verb = if active {
            "Marking goal status"
        } else {
            "Marked goal status"
        };
        return summary_detail_value(&tool.summary, "Goal status: ")
            .map_or_else(|| verb.to_owned(), |status| format!("{verb} as {status}"));
    }

    if let Some((kind, value)) = webfetch_input(tool) {
        return match (kind, active) {
            ("webfetch.query", true) => format!("Web searching \"{value}\""),
            ("webfetch.query", false) => format!("Web searched \"{value}\""),
            ("webfetch.url", true) => format!("Web viewing {value}"),
            _ => format!("Web viewed {value}"),
        };
    }
    if tool.name == "surface_query" {
        let verb = if active {
            "Searching surfaces"
        } else {
            "Searched surfaces"
        };
        return summary_detail_value(&tool.summary, "Surface query: ").map_or_else(
            || verb.to_owned(),
            |query| format!("{verb} for \"{query}\""),
        );
    }
    let surface_verb = match (tool.name.as_str(), active) {
        ("surface_read" | "surface_get" | "surface_threat_model_get", true) => Some("Inspecting"),
        ("surface_read" | "surface_get" | "surface_threat_model_get", false) => Some("Inspected"),
        ("surface_save" | "surface_add" | "surface_edit", true) => Some("Persisting"),
        ("surface_save" | "surface_add" | "surface_edit", false) => Some("Persisted"),
        ("surface_threat_model_edit" | "surface_threat_model_remove", true) => Some("Modeling"),
        ("surface_threat_model_edit" | "surface_threat_model_remove", false) => Some("Modeled"),
        _ => None,
    };
    if let Some(verb) = surface_verb {
        return summary_detail_value(&tool.summary, "Surface name: ").map_or_else(
            || format!("{verb} a surface"),
            |name| format!("{verb} surface of {name}"),
        );
    }
    if tool.name == "findings_query" {
        let verb = if active {
            "Searching findings"
        } else {
            "Searched findings"
        };
        return summary_detail_value(&tool.summary, "Finding query: ").map_or_else(
            || verb.to_owned(),
            |query| format!("{verb} for \"{query}\""),
        );
    }
    let finding_verb = match (tool.name.as_str(), active) {
        ("findings_read" | "findings_history", true) => Some("Inspecting"),
        ("findings_read" | "findings_history", false) => Some("Inspected"),
        ("findings_create", true) => Some("Creating"),
        ("findings_create", false) => Some("Created"),
        (
            "findings_update"
            | "findings_update_details"
            | "findings_update_candidate"
            | "findings_update_validation"
            | "findings_update_screening"
            | "findings_update_report",
            true,
        ) => Some("Updating"),
        (
            "findings_update"
            | "findings_update_details"
            | "findings_update_candidate"
            | "findings_update_validation"
            | "findings_update_screening"
            | "findings_update_report",
            false,
        ) => Some("Updated"),
        ("findings_complete_state", true) => Some("Transitioning"),
        ("findings_complete_state", false) => Some("Transitioned"),
        ("findings_reject", true) => Some("Rejecting"),
        ("findings_reject", false) => Some("Rejected"),
        _ => None,
    };
    if let Some(verb) = finding_verb {
        return summary_detail_value(&tool.summary, "Finding title: ").map_or_else(
            || format!("{verb} a finding"),
            |title| format!("{verb} finding of {title}"),
        );
    }
    let (present, past, prefix) = match tool.name.as_str() {
        "read" => ("Reading", "Read", "Read "),
        "write" => ("Writing", "Wrote", "Write "),
        "edit" => ("Editing", "Edited", "Edit "),
        "bash" | "sh" | "zsh" | "powershell" | "shell" => ("Running", "Ran", "Run "),
        _ => {
            return if active {
                format!("{}…", tool.summary)
            } else {
                tool.summary.clone()
            };
        }
    };
    let value = tool.summary.strip_prefix(prefix).or_else(|| {
        tool.summary
            .split_once(": ")
            .and_then(|(_, rest)| rest.strip_prefix(prefix))
    });
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return tool.summary.clone();
    };
    format!("{} {value}", if active { present } else { past })
}

fn combined_tool_series_label(tools: &[&SessionToolSummary], active: bool) -> String {
    if tools.len() == 1 {
        return tool_single_label(tools[0], active);
    }
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for tool in tools {
        let Some(kind) = tool_series_kind(tool) else {
            return tool.summary.clone();
        };
        if let Some((_, count)) = counts.iter_mut().find(|(name, _)| *name == kind) {
            *count += 1;
        } else {
            counts.push((kind, 1));
        }
    }
    counts
        .into_iter()
        .enumerate()
        .map(|(index, (name, count))| {
            if let Some(label) = swarm_tool_label(name, active) {
                let label = if count == 1 {
                    label.to_owned()
                } else {
                    format!("{label} ({count} calls)")
                };
                if index == 0 {
                    return label;
                }
                let (first, rest) = label.split_at(1);
                return format!("{}{rest}", first.to_lowercase());
            }
            let (present, past, noun, plural) = match name {
                "read" => ("Reading", "Read", "file", "files"),
                "write" => ("Writing", "Wrote", "file", "files"),
                "edit" => ("Editing", "Edited", "file", "files"),
                "command" => ("Running", "Ran", "command", "commands"),
                "webfetch.query" => ("Web searching", "Web searched", "query", "queries"),
                "webfetch.url" => ("Web viewing", "Web viewed", "page", "pages"),
                "surface_query" => (
                    "Searching surfaces for",
                    "Searched surfaces for",
                    "query",
                    "queries",
                ),
                "surface_read" => ("Inspecting", "Inspected", "surface", "surfaces"),
                "surface_save" => ("Persisting", "Persisted", "surface", "surfaces"),
                "surface_threat_model_edit" => ("Modeling", "Modeled", "surface", "surfaces"),
                "findings_query" => (
                    "Searching findings for",
                    "Searched findings for",
                    "query",
                    "queries",
                ),
                "findings_read" => ("Inspecting", "Inspected", "finding", "findings"),
                "findings_create" => ("Creating", "Created", "finding", "findings"),
                "findings_update" => ("Updating", "Updated", "finding", "findings"),
                "findings_complete_state" => {
                    ("Transitioning", "Transitioned", "finding", "findings")
                }
                "findings_reject" => ("Rejecting", "Rejected", "finding", "findings"),
                "agent_feedback" => ("Providing", "Provided", "feedback", "feedback"),
                "goal_status" => ("Marking", "Marked", "status", "times"),
                _ => unreachable!("only supported tools can form a series"),
            };
            let verb = if active { present } else { past };
            let verb = if index == 0 {
                verb.to_owned()
            } else {
                verb.to_lowercase()
            };
            if name == "agent_feedback" {
                format!("{verb} agent feedback")
            } else if name == "goal_status" {
                if count == 1 {
                    let label = tools.iter().find(|tool| tool.name == name).map_or_else(
                        || format!("{verb} goal status"),
                        |tool| tool_single_label(tool, active),
                    );
                    if index == 0 {
                        label
                    } else {
                        let (first, rest) = label.split_at(1);
                        format!("{}{rest}", first.to_lowercase())
                    }
                } else {
                    format!("{verb} goal status {count} times")
                }
            } else if count == 1 && matches!(name, "surface_query" | "findings_query") {
                verb.trim_end_matches(" for").to_owned()
            } else if count == 1 {
                let article = if noun.starts_with(['a', 'e', 'i', 'o', 'u']) {
                    "an"
                } else {
                    "a"
                };
                format!("{verb} {article} {noun}")
            } else {
                format!("{verb} {count} {plural}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn transcript_tool_series(
    tools: &[&SessionToolSummary],
    active: bool,
    saved: bool,
    state: &State,
    theme: ThemeStyle<'_>,
) -> El {
    let first = tools[0];
    let label = if first.name == beale_contracts::swarm::sleep::TOOL {
        let sleep = state
            .session_live_events
            .iter()
            .rev()
            .filter_map(|event| event.sleep.as_ref())
            .find(|sleep| sleep.tool_id == first.id);
        sleep_tool_label(first, active, sleep, message_time_now())
    } else {
        combined_tool_series_label(tools, active)
    };
    if tools.len() == 1 {
        return transcript_tool_view(first, state, theme, saved, &label);
    }
    let expanded = state.expanded_tool_series_id.as_deref() == Some(first.id.as_str());
    let id = first.id.clone();
    let mut series = col()
        .key(format!("session-tool-series-{}", first.id))
        .w_full()
        .gap(4.0)
        .child(
            row()
                .key(format!("session-tool-series-button-{}", first.id))
                .w_full()
                .gap(10.0)
                .py(3.0)
                .on_press(move |state: &mut State| {
                    if state.expanded_tool_series_id.as_deref() == Some(id.as_str()) {
                        state.expanded_tool_series_id = None;
                        state.clear_tool_detail();
                    } else {
                        state.expanded_tool_series_id = Some(id.clone());
                    }
                })
                .child(
                    icon(
                        if matches!(
                            first.name.as_str(),
                            "bash" | "sh" | "zsh" | "powershell" | "shell"
                        ) {
                            &TERMINAL
                        } else {
                            &WRENCH
                        },
                        16.0,
                    )
                    .color(theme.color("#969696")),
                )
                .child(
                    text(label)
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color(if tools.iter().any(|tool| tool.is_error) {
                            "#e07676"
                        } else {
                            "#969696"
                        }))
                        .fade_truncate(),
                )
                .child(
                    icon(
                        if expanded {
                            &CHEVRON_DOWN
                        } else {
                            &CHEVRON_RIGHT
                        },
                        13.0,
                    )
                    .color(theme.color("#777777")),
                ),
        );
    if expanded {
        for tool in tools {
            series = series.child(transcript_tool_view(
                tool,
                state,
                theme,
                saved,
                &tool.summary,
            ));
        }
    }
    series
}

fn sleep_tool_label(
    tool: &SessionToolSummary,
    active: bool,
    sleep: Option<&beale_contracts::v1::SessionSleepState>,
    now_ms: u64,
) -> String {
    let reason = tool
        .summary
        .split_once(" with reason: ")
        .map_or("Waiting for Swarm activity", |(_, reason)| reason);
    if !tool.is_error && sleep.is_some_and(|sleep| sleep.phase == "urgent") {
        return format!("Woken by urgent message with reason: {reason}");
    }
    if !active {
        return format!(
            "{} with reason: {reason}",
            if tool.is_error {
                "Sleep stopped"
            } else {
                "Sleep completed"
            }
        );
    }
    let Some(sleep) = sleep else {
        return format!("Preparing sleep with reason: {reason}");
    };
    if sleep.phase == "pending" {
        return format!("Running pending commands with reason: {reason}");
    }
    if sleep.phase == "finished" {
        return format!("Finished waiting with reason: {reason}");
    }
    let seconds = sleep.deadline_ms.saturating_sub(now_ms).div_ceil(1000);
    let length = if seconds >= 3600 {
        format!(
            "{}h {}m {}s",
            seconds / 3600,
            (seconds % 3600) / 60,
            seconds % 60
        )
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    };
    let phase = if sleep.phase == "polling" {
        " · polling"
    } else {
        ""
    };
    format!("Sleeping for {length} with reason: {reason}{phase}")
}

pub(crate) fn sleep_countdown_active(state: &State) -> bool {
    state.session_live_events.iter().any(|event| {
        event.kind == SessionStreamKind::ToolStarted as i32
            && event
                .tool
                .as_ref()
                .is_some_and(|tool| tool.name == beale_contracts::swarm::sleep::TOOL)
    })
}

fn transcript_tool_view(
    tool: &SessionToolSummary,
    state: &State,
    theme: ThemeStyle<'_>,
    saved: bool,
    label: &str,
) -> El {
    let expanded = state.expanded_tool_id.as_deref() == Some(&tool.id);
    let id = tool.id.clone();
    let mut entry = col()
        .key(format!("session-tool-{}", tool.id))
        .w_full()
        .gap(6.0)
        .child(
            row()
                .key(format!("session-tool-button-{}", tool.id))
                .w_full()
                .gap(10.0)
                .py(3.0)
                .on_press(move |state: &mut State| toggle_tool_detail(state, id.clone()))
                .child(
                    icon(
                        if matches!(
                            tool.name.as_str(),
                            "bash" | "sh" | "zsh" | "powershell" | "shell"
                        ) {
                            &TERMINAL
                        } else {
                            &WRENCH
                        },
                        16.0,
                    )
                    .color(theme.color("#969696")),
                )
                .child(
                    text(label.to_owned())
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color(if tool.is_error { "#e07676" } else { "#969696" }))
                        .fade_truncate(),
                )
                .child(
                    icon(
                        if expanded {
                            &CHEVRON_DOWN
                        } else {
                            &CHEVRON_RIGHT
                        },
                        13.0,
                    )
                    .color(theme.color("#777777")),
                ),
        );
    if expanded {
        let mut detail = col()
            .key(format!("session-tool-detail-{}", tool.id))
            .w_full()
            .gap(6.0)
            .px(12.0)
            .pl(26.0)
            .py(10.0)
            .radius(8.0)
            .continuous_corners()
            .fill(theme.color("#181818"));
        if let Some(page) = state.tool_detail.as_ref().filter(|page| page.id == tool.id) {
            let sleep_details = (tool.name == beale_contracts::swarm::sleep::TOOL)
                .then(|| format_sleep_details(&page.arguments))
                .flatten();
            detail = detail
                .child(
                    text(if sleep_details.is_some() {
                        "Sleep details"
                    } else {
                        "Arguments"
                    })
                    .font(ui_font(12.0, 600.0))
                    .color(theme.color("#969696")),
                )
                .child(
                    text(sleep_details.unwrap_or_else(|| page.arguments.clone()))
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#d0d0d0"))
                        .wrap(),
                )
                .child(
                    text(if page.total_bytes == 0 && state.session_busy {
                        "Running…".to_owned()
                    } else {
                        format!(
                            "Result · bytes {}–{} of {}",
                            page.offset + 1,
                            page.next_offset,
                            page.total_bytes
                        )
                    })
                    .font(ui_font(12.0, 600.0))
                    .color(theme.color("#969696")),
                )
                .child(
                    text(page.output.clone())
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#d0d0d0"))
                        .wrap(),
                );
            if page.next_offset < page.total_bytes
                && !state.tool_detail_busy
                && (saved || !state.session_busy)
            {
                let id = tool.id.clone();
                let offset = page.next_offset;
                detail = detail.child(
                    el().key(format!("session-tool-more-{}", tool.id))
                        .px(8.0)
                        .py(5.0)
                        .radius(7.0)
                        .continuous_corners()
                        .fill(theme.color("#282828"))
                        .hover(theme.color("#383838"))
                        .on_press(move |state: &mut State| {
                            load_tool_detail_page(state, id.clone(), offset)
                        })
                        .child(
                            text("Next page")
                                .font(ui_font(12.0, 400.0))
                                .color(theme.color("#d0d0d0")),
                        ),
                );
            }
            if page.offset > 0 && !state.tool_detail_busy {
                let id = tool.id.clone();
                detail = detail.child(
                    el().key(format!("session-tool-start-{}", tool.id))
                        .px(8.0)
                        .py(5.0)
                        .radius(7.0)
                        .continuous_corners()
                        .fill(theme.color("#282828"))
                        .hover(theme.color("#383838"))
                        .on_press(move |state: &mut State| {
                            load_tool_detail_page(state, id.clone(), 0)
                        })
                        .child(
                            text("First page")
                                .font(ui_font(12.0, 400.0))
                                .color(theme.color("#d0d0d0")),
                        ),
                );
            }
            if page.next_offset < page.total_bytes && state.session_busy && !saved {
                detail = detail.child(
                    text("More output becomes available when this turn finishes.")
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#969696")),
                );
            }
        } else if state.tool_detail_busy {
            detail = detail.child(
                text("Loading tool details…")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#969696")),
            );
        }
        if !state.tool_detail_error.is_empty() {
            detail = detail.child(
                text(state.tool_detail_error.clone())
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#e07676")),
            );
        }
        entry = entry.child(detail);
    }
    entry
}

fn format_sleep_details(arguments: &str) -> Option<String> {
    let request: beale_contracts::swarm::sleep::Request = serde_json::from_str(arguments).ok()?;
    let command = |command: &beale_contracts::swarm::sleep::Command| {
        format!(
            "Shell: {} · Machine: {} · Timeout: {}s\n{}",
            command.shell.as_deref().unwrap_or("Default"),
            command
                .machine
                .as_deref()
                .unwrap_or("Coordinating app server"),
            command.timeout_seconds,
            command.command
        )
    };
    let mut detail = format!(
        "Reason: {}\nDuration: {} seconds",
        request.reason, request.duration_seconds
    );
    if let Some(poll) = request.polling {
        detail.push_str(&format!(
            "\n\nPoll every {} seconds (exit 0 ends the wait):\n{}",
            poll.interval_seconds,
            command(&poll.command)
        ));
    }
    for (index, pending) in request.pending_commands.iter().enumerate() {
        detail.push_str(&format!(
            "\n\nPending command {}:\n{}",
            index + 1,
            command(pending)
        ));
    }
    Some(detail)
}

pub(crate) fn transcript_reasoning(
    content: String,
    key: String,
    streaming: bool,
    theme: ThemeStyle<'_>,
) -> El {
    row()
        .key(key)
        .w_full()
        .gap(10.0)
        .py(3.0)
        .child(icon(&BRAIN, 18.0).color(theme.color("#969696")))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(transcript_markdown(content, theme, streaming, true)),
        )
}

fn work_duration(ms: u64) -> String {
    let seconds = ms / 1_000;
    let hours = seconds / 3_600;
    let minutes = (seconds / 60) % 60;
    let remaining_seconds = seconds % 60;
    let mut parts = Vec::with_capacity(3);
    if hours > 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes > 0 {
        parts.push(format!("{minutes}m"));
    }
    if remaining_seconds > 0 || parts.is_empty() {
        parts.push(format!("{remaining_seconds}s"));
    }
    parts.join(" ")
}

pub(crate) fn work_header(
    key: String,
    index: usize,
    duration_ms: u64,
    working: bool,
    expanded: bool,
    theme: ThemeStyle<'_>,
) -> El {
    let label = if duration_ms == 0 {
        if working { "Working" } else { "Worked" }.to_owned()
    } else {
        format!(
            "{} for {}",
            if working { "Working" } else { "Worked" },
            work_duration(duration_ms)
        )
    };
    let label_key = format!("{key}-label");
    let mut header = row().key(key).w_full().gap(5.0).child(
        text(label)
            .key(label_key)
            .font(ui_font(14.0, 400.0))
            .color(theme.color("#969696")),
    );
    if !working {
        header = header
            .on_press(move |state: &mut State| {
                if !state.session_work_expanded.insert(index) {
                    state.session_work_expanded.remove(&index);
                }
            })
            .child(
                icon(
                    if expanded {
                        &CHEVRON_DOWN
                    } else {
                        &CHEVRON_RIGHT
                    },
                    14.0,
                )
                .color(theme.color("#777777")),
            );
    }
    header
}

fn previous_input(state: &mut State) {
    let entries = state
        .active_session
        .as_ref()
        .map(|detail| input_history::session_entries(&detail.messages))
        .unwrap_or_default();
    if let Some(value) = state
        .session_input_history
        .previous(&entries, &state.new_research_prompt.text)
    {
        state.new_research_prompt.replace_text(value);
    }
}

fn next_input(state: &mut State) {
    let entries = state
        .active_session
        .as_ref()
        .map(|detail| input_history::session_entries(&detail.messages))
        .unwrap_or_default();
    if let Some(value) = state.session_input_history.next(&entries) {
        state.new_research_prompt.replace_text(value);
    }
}

fn composer_history_key(state: &mut State, event: &KeyEvent, _: &mut Tx) -> bool {
    if event.mods.shift
        || event.mods.cmd
        || event.mods.alt
        || event.mods.ctrl
        || event.mods.logo
        || state.new_research_prompt.preedit().is_some()
    {
        return false;
    }

    match event.key {
        Key::Up => {
            let entries = state
                .active_session
                .as_ref()
                .map(|detail| input_history::session_entries(&detail.messages))
                .unwrap_or_default();
            if !state.session_input_history.can_previous(entries.len())
                || (!state.session_input_history.can_next()
                    && state
                        .new_research_prompt
                        .line_of_byte(state.new_research_prompt.focus)
                        > 0)
            {
                return false;
            }
            previous_input(state);
            true
        }
        Key::Down if state.session_input_history.can_next() => {
            next_input(state);
            true
        }
        _ => false,
    }
}

fn normalize_positive_limit(edit: &mut TextEdit, max: u64) {
    let original = edit.text.as_bytes();
    let mut normalized = String::new();
    let mut value = 0_u64;
    let mut anchor = 0;
    let mut focus = 0;
    let mut at_limit = false;
    for (index, byte) in original.iter().copied().enumerate() {
        if byte.is_ascii_digit() && !at_limit {
            let digit = u64::from(byte - b'0');
            if !(normalized.is_empty() && digit == 0) {
                if let Some(next) = value
                    .checked_mul(10)
                    .and_then(|current| current.checked_add(digit))
                {
                    if next <= max {
                        value = next;
                        normalized.push(char::from(byte));
                        if index < edit.anchor {
                            anchor += 1;
                        }
                        if index < edit.focus {
                            focus += 1;
                        }
                    } else {
                        at_limit = true;
                    }
                } else {
                    at_limit = true;
                }
            }
        }
    }
    if normalized != edit.text {
        edit.replace_text(normalized);
        edit.set_selection(anchor, focus);
    }
}

fn ribbon_status_hexagon(key: &'static str, theme: ThemeStyle<'_>) -> El {
    icon(&HEXAGON_FILLED, 7.0)
        .key(key)
        .absolute(20.0, 1.0)
        .color(theme.color("#72b783"))
}

fn time_left_shorthand(seconds: u64) -> String {
    let mut parts = Vec::new();
    if seconds >= 3_600 {
        parts.push(format!("{}h", seconds / 3_600));
    }
    if !(seconds / 60).is_multiple_of(60) {
        parts.push(format!("{}m", seconds / 60 % 60));
    }
    if !seconds.is_multiple_of(60) || parts.is_empty() {
        parts.push(format!("{}s", seconds % 60));
    }
    parts.join(" ")
}

fn time_left_value(state: &State) -> String {
    time_left_value_at(state, message_time_now())
}

fn time_left_value_at(state: &State, now_ms: u64) -> String {
    if let Some(detail) = &state.active_session {
        if detail.time_limit_soft_ms == 0 {
            return "∞".to_owned();
        }
        return time_left_shorthand(
            detail
                .time_limit_soft_ms
                .saturating_sub(now_ms)
                .div_ceil(1_000),
        );
    }
    let minutes = state.new_research_time_limit_minutes.text.trim();
    if minutes.is_empty() {
        "∞".to_owned()
    } else {
        minutes.parse::<u64>().map_or_else(
            |_| "—".to_owned(),
            |value| time_left_shorthand(value.saturating_mul(60)),
        )
    }
}

fn time_limit_label(state: &State) -> String {
    let minutes = state.active_session.as_ref().map_or_else(
        || crate::parse_positive_limit(&state.new_research_time_limit_minutes.text),
        |detail| Some(detail.time_limit_minutes),
    );
    match minutes {
        Some(0) => "Untimed".into(),
        Some(minutes) => format!("{} Limit", time_left_shorthand(minutes.saturating_mul(60))),
        None => "— Limit".into(),
    }
}

fn time_left_control(state: &State, theme: ThemeStyle<'_>) -> El {
    let draft = state.active_session.is_none();
    let label = time_limit_label(state);
    let value = time_left_value(state);
    let mut control = row()
        .key("new-research-time-left-control")
        .role(if draft { "button" } else { "status" })
        .label(format!("{label}, {value} remaining"))
        .h(32.0)
        .px(9.0)
        .center_y()
        .gap(6.0)
        .radius(16.0)
        .continuous_corners()
        .fill(if state.new_research_time_left_open {
            theme.color("#303030")
        } else {
            Color::TRANSPARENT
        })
        .child(icon(&CLOCK, 16.0).color(theme.color("#b8b8b8")))
        .child(
            text(label)
                .key("new-research-time-limit-label")
                .font(ui_font(13.0, 450.0))
                .color(theme.color("#eeeeee")),
        )
        .child(
            text(value)
                .key("new-research-time-remaining")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#888888")),
        );
    if draft {
        control = control
            .hover(theme.color("#303030"))
            .on_press(|state: &mut State| {
                state.new_research_time_left_open = !state.new_research_time_left_open;
                state.new_research_capacity_open = false;
                state.composer_menu_open = false;
                state.session_swarm_limit_open = false;
            });
    }
    control
}

fn capacity_label(limit: u32) -> String {
    if limit == 0 {
        "∞ Agents".into()
    } else {
        format!("{limit} Agents")
    }
}

fn active_agent_count(state: &State) -> usize {
    let workers = crate::session_sidenav::subagent_entries(
        state.active_session.as_ref(),
        &state.session_live_events,
    );
    workers
        .iter()
        .filter(|agent| {
            matches!(
                agent.status.as_str(),
                "active" | "dispatching" | "stopping" | "uncertain"
            )
        })
        .count()
        + usize::from(state.session_busy)
}

fn draft_capacity_control(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    if !subagents_selected(state) {
        return None;
    }
    let value = crate::parse_swarm_limit(&state.new_research_swarm_max_agents.text)
        .map_or_else(|| "— Agents".into(), capacity_label);
    Some(
        row()
            .key("new-research-capacity-control")
            .role("button")
            .label(format!("{value}, 0 Active"))
            .h(32.0)
            .px(9.0)
            .center_y()
            .gap(6.0)
            .radius(16.0)
            .continuous_corners()
            .fill(if state.new_research_capacity_open {
                theme.color("#303030")
            } else {
                Color::TRANSPARENT
            })
            .hover(theme.color("#303030"))
            .on_press(|state: &mut State| {
                state.new_research_capacity_open = !state.new_research_capacity_open;
                state.new_research_time_left_open = false;
                state.composer_menu_open = false;
            })
            .child(icon(&CAPACITY, 16.0).color(theme.color("#b8b8b8")))
            .child(
                text(value)
                    .key("new-research-capacity-label")
                    .font(ui_font(13.0, 450.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                text("0 Active")
                    .key("new-research-active-agents")
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#888888")),
            ),
    )
}

pub(crate) fn show_composer_model_selector(_state: &State) -> bool {
    true
}

fn session_swarm_limit_control(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let detail = state.active_session.as_ref()?;
    if !matches!(
        detail.compute.as_ref()?.swarm_configuration.as_str(),
        "subagents" | "oai_948"
    ) {
        return None;
    }
    let value = capacity_label(detail.swarm_max_agents);
    let active = format!("{} Active", active_agent_count(state));
    Some(
        row()
            .key("session-swarm-limit-control")
            .role("button")
            .label(format!("{value}, {active}"))
            .h(32.0)
            .px(9.0)
            .center_y()
            .gap(5.0)
            .radius(16.0)
            .continuous_corners()
            .fill(if state.session_swarm_limit_open {
                theme.color("#303030")
            } else {
                Color::TRANSPARENT
            })
            .hover(theme.color("#303030"))
            .on_press(|state: &mut State| {
                state.session_swarm_limit_open = !state.session_swarm_limit_open;
                state.composer_menu_open = false;
                state.new_research_capacity_open = false;
                state.new_research_time_left_open = false;
                if state.session_swarm_limit_open {
                    let value = state
                        .active_session
                        .as_ref()
                        .map_or(0, |detail| detail.swarm_max_agents);
                    state.session_swarm_limit_edit = TextEdit::new(if value == 0 {
                        String::new()
                    } else {
                        value.to_string()
                    });
                }
            })
            .child(icon(&CAPACITY, 16.0).color(theme.color("#b8b8b8")))
            .child(
                text(value)
                    .key("session-capacity-label")
                    .font(ui_font(13.0, 450.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                text(active)
                    .key("session-active-agents")
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#888888")),
            ),
    )
}

pub(crate) fn swarm_limit_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    in_place_menu::popup_surface(
        col()
            .key("session-swarm-limit-menu")
            .role("menu")
            .label("Capacity")
            .w(220.0)
            .padding(10.0)
            .gap(8.0)
            .child(
                text("Maximum concurrent agents")
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                text_input(&state.session_swarm_limit_edit, ui_font(13.0, 400.0))
                    .key("session-swarm-limit-input")
                    .label("Maximum agents")
                    .single_line()
                    .w_full()
                    .h(34.0)
                    .padding(8.0)
                    .placeholder("∞", theme.color("#888888"))
                    .radius(8.0)
                    .continuous_corners()
                    .fill(theme.color("#303030"))
                    .color(theme.color("#eeeeee"))
                    .on_edit(|state: &mut State| &mut state.session_swarm_limit_edit)
                    .on_input_change(|state: &mut State, _| {
                        normalize_positive_limit(
                            &mut state.session_swarm_limit_edit,
                            u64::from(beale_contracts::MAX_SESSION_SWARM_MAX_AGENTS),
                        );
                    }),
            )
            .child(
                text("Leave blank for unlimited agents.")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#888888")),
            )
            .child(
                row()
                    .key("session-swarm-limit-apply")
                    .role("button")
                    .label("Apply Swarm maximum")
                    .w_full()
                    .h(32.0)
                    .center()
                    .radius(7.0)
                    .fill(theme.color("#383838"))
                    .hover(theme.color("#4a4a4a"))
                    .on_press(update_session_swarm_limit)
                    .child(
                        text(if state.session_swarm_limit_busy {
                            "Applying…"
                        } else {
                            "Apply"
                        })
                        .font(ui_font(13.0, 500.0))
                        .color(theme.color("#eeeeee")),
                    ),
            ),
        crate::content_surface_background(&state.appearance),
    )
    .border(1.0, theme.color("#3a3a3a"))
    .anchored_fit("session-swarm-limit-control", Side::Top, Align::Start, 4.0)
}

pub(crate) fn draft_capacity_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    in_place_menu::popup_surface(
        col()
            .key("new-research-capacity-menu")
            .role("menu")
            .label("Capacity")
            .w(220.0)
            .padding(10.0)
            .gap(8.0)
            .child(
                text("Maximum concurrent agents")
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                text_input(&state.new_research_swarm_max_agents, ui_font(13.0, 400.0))
                    .key("new-research-capacity-input")
                    .label("Maximum agents")
                    .single_line()
                    .w_full()
                    .h(34.0)
                    .padding(8.0)
                    .placeholder("∞", theme.color("#888888"))
                    .radius(8.0)
                    .continuous_corners()
                    .fill(theme.color("#303030"))
                    .color(theme.color("#eeeeee"))
                    .on_edit(|state: &mut State| &mut state.new_research_swarm_max_agents)
                    .on_input_change(|state: &mut State, _| {
                        normalize_positive_limit(
                            &mut state.new_research_swarm_max_agents,
                            u64::from(beale_contracts::MAX_SESSION_SWARM_MAX_AGENTS),
                        )
                    }),
            )
            .child(
                text("Leave blank for unlimited agents.")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#888888")),
            ),
        crate::content_surface_background(&state.appearance),
    )
    .border(1.0, theme.color("#3a3a3a"))
    .anchored_fit(
        "new-research-capacity-control",
        Side::Top,
        Align::Start,
        4.0,
    )
}

pub(crate) fn draft_time_left_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    in_place_menu::popup_surface(
        col()
            .key("new-research-time-left-menu")
            .role("menu")
            .label("Time limit")
            .w(240.0)
            .padding(10.0)
            .gap(8.0)
            .child(
                text("Minutes before wind-down")
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#eeeeee")),
            )
            .child(
                text_input(&state.new_research_time_limit_minutes, ui_font(13.0, 400.0))
                    .key("new-research-time-limit")
                    .label("Time limit in minutes")
                    .single_line()
                    .w_full()
                    .h(34.0)
                    .padding(8.0)
                    .placeholder("∞", theme.color("#888888"))
                    .radius(8.0)
                    .continuous_corners()
                    .fill(theme.color("#303030"))
                    .color(theme.color("#eeeeee"))
                    .on_edit(|state: &mut State| &mut state.new_research_time_limit_minutes)
                    .on_input_change(|state: &mut State, _| {
                        normalize_positive_limit(
                            &mut state.new_research_time_limit_minutes,
                            beale_contracts::MAX_SESSION_TIME_LIMIT_MINUTES,
                        )
                    }),
            )
            .child(
                text("Leave blank for no limit. Up to 10 minutes to finish after wind-down.")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#888888")),
            ),
        crate::content_surface_background(&state.appearance),
    )
    .border(1.0, theme.color("#3a3a3a"))
    .anchored_fit(
        "new-research-time-left-control",
        Side::Top,
        Align::Start,
        4.0,
    )
}

fn composer_model_control(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    if state.auth_loaded && !has_configured_provider(state) {
        return Some(
            text("No provider configured. Add one in Settings to start research.")
                .key("new-research-provider-warning")
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(13.0, 500.0))
                .color(theme.color("#dca15f")),
        );
    }
    if !show_composer_model_selector(state) {
        return None;
    }
    let choices = choices(state);
    let selected = selected(state, &choices);
    let model_label = selected.map_or_else(
        || {
            if let Some(saved) = &state.new_research_model {
                return format!("{} · unavailable", saved.id.replace('-', " "));
            }
            if let Some(provider) = state
                .lead_provider
                .filter(|_| has_configured_provider(state))
            {
                let method = effective_model_method(&state.auth_status[provider.index()]);
                if state.model_errors[catalog_index(provider, method)].is_empty() {
                    format!("{} · Loading models…", provider.name())
                } else {
                    format!("{} · Retry models", provider.name())
                }
            } else {
                "Choose a model".to_owned()
            }
        },
        |choice| choice.name.clone(),
    );
    let model_accessible_label = selected.map_or_else(
        || "Lead model unavailable".to_owned(),
        |choice| {
            format!(
                "Lead model: {} {}",
                provider_label(state, &choice.selection),
                choice.name
            )
        },
    );
    let mut model_button = row()
        .key("new-research-model-control")
        .role("button")
        .label(model_accessible_label)
        .h(32.0)
        .min_w(0.0)
        .max_w(250.0)
        .px(8.0)
        .center_y()
        .gap(7.0)
        .radius(16.0)
        .continuous_corners()
        .fill(if state.composer_menu_open {
            theme.color("#303030")
        } else {
            Color::TRANSPARENT
        })
        .child(if let Some(choice) = selected {
            icon(choice.selection.provider.logo(), 16.0).color(theme.color("#b8b8b8"))
        } else {
            el().size(16.0, 16.0)
        })
        .child(
            text(model_label)
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(13.0, 450.0))
                .color(theme.color(if selected.is_some() {
                    "#b8b8b8"
                } else {
                    "#888888"
                })),
        )
        .child(
            text(state.new_research_effort.label())
                .min_w(0.0)
                .fade_truncate()
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#888888")),
        );
    if !choices.is_empty() || has_configured_provider(state) {
        model_button = model_button
            .hover(theme.color("#303030"))
            .on_press(toggle_menu);
    }
    Some(model_button)
}

fn composer_action(state: &State, theme: ThemeStyle<'_>, has_workspaces: bool) -> El {
    let has_text = !state.new_research_prompt.text.trim().is_empty();

    let sending = !state.session_busy;
    let available = has_workspaces && has_text && sending && state.session_recovery.is_none();
    let can_stop = state.session_busy && state.session_stop_id.is_some() && !state.session_stopping;
    let mut button = el()
        .key(if sending {
            "new-research-send"
        } else {
            "new-research-stop"
        })
        .role("button")
        .label(if state.session_busy && state.session_stopping {
            "Stopping session"
        } else if state.session_busy {
            "Stop session"
        } else {
            "Send message"
        })
        .size(28.0, 28.0)
        .center()
        .radius(14.0)
        .fill(if available || can_stop {
            theme.accent()
        } else {
            theme.color("#303030")
        })
        .child(
            icon(if sending { &ARROW_RIGHT } else { &STOP }, 16.0).color(
                if available || can_stop {
                    theme.accent_ink()
                } else {
                    theme.color("#777777")
                },
            ),
        );
    if can_stop {
        button = button
            .hover(theme.color("#eeeeee"))
            .on_press(crate::stop_session_turn);
    } else if available {
        button = button
            .hover(theme.color("#eeeeee"))
            .on_press(start_session_turn);
    }
    let orchestrated = state
        .active_session
        .as_ref()
        .and_then(|detail| detail.compute.as_ref())
        .map_or(subagents_selected(state), |compute| {
            matches!(
                compute.swarm_configuration.as_str(),
                "subagents" | "oai_948"
            )
        });
    if state.session_busy && state.session_stop_id.is_some() && has_text && orchestrated {
        let steering = el()
            .key("new-research-steer")
            .role("button")
            .label("Send direction to main agent")
            .size(28.0, 28.0)
            .center()
            .radius(14.0)
            .fill(if state.session_steering_pending {
                theme.color("#303030")
            } else {
                theme.accent()
            })
            .child(
                icon(&ARROW_RIGHT, 16.0).color(if state.session_steering_pending {
                    theme.color("#777777")
                } else {
                    theme.accent_ink()
                }),
            );
        let steering = if state.session_steering_pending {
            steering
        } else {
            steering
                .hover(theme.color("#eeeeee"))
                .on_press(crate::send_session_steering)
        };
        return row().gap(8.0).center_y().child(steering).child(button);
    }
    button
}

pub(crate) fn transcript_visible(state: &State) -> bool {
    state.active_session.is_some()
        || state.session_pending_prompt.is_some()
        || state.session_busy
        || !state.session_error.is_empty()
}

pub(crate) fn render(
    state: &State,
    theme: ThemeStyle<'_>,
    available_width: f32,
    composer_height: f32,
) -> El {
    let has_workspaces = !state.workspaces.is_empty();
    let no_workspaces = state.workspace_list_loaded && !has_workspaces;
    let show_draft_controls = state.active_session.is_none() && !state.session_busy;
    let model_control = composer_model_control(state, theme);
    let show_ribbon = show_draft_controls || model_control.is_some();
    let input_font = ui_font(15.0, 400.0);
    let composer_input = if has_workspaces {
        let input = text_input(&state.new_research_prompt, input_font)
            .key("new-research-composer-input")
            .role("textbox")
            .label("Research objective")
            .w_full()
            .px(7.0)
            .py(5.0)
            .color(theme.color("#eeeeee"))
            .placeholder("Research with Beale", theme.color("#888888"))
            .on_edit(|state: &mut State| &mut state.new_research_prompt)
            .on_input_change(|state: &mut State, _| state.session_input_history.reset())
            .on_input_key(composer_history_key)
            .on_submit(|state: &mut State, _| state.new_research_prompt.insert("\n"));
        auto_grow(input, 1, 8).grow(1.0).min_w(0.0)
    } else {
        el().key("new-research-composer-input")
            .role("textbox")
            .label("Research objective unavailable until a workspace is added")
            .grow(1.0)
            .min_w(0.0)
            .px(7.0)
            .py(5.0)
            .child(
                text(if state.new_research_prompt.text.is_empty() {
                    "Research with Beale".to_owned()
                } else {
                    state.new_research_prompt.text.clone()
                })
                .font(input_font)
                .color(theme.color("#707070"))
                .wrap()
                .max_lines(8),
            )
    };
    let composer = row()
        .key("new-research-composer")
        .w_full()
        .min_h(0.0)
        .px(7.0)
        .py(14.0)
        .gap(6.0)
        .center_y()
        .mt(-8.0)
        .radius(20.0)
        .continuous_corners()
        .fill(theme.form_surface())
        .border(1.0, theme.color("#2a2a2a"))
        .child(composer_input)
        .child(composer_action(state, theme, has_workspaces));
    let workspace_warning = no_workspaces.then(|| {
        text("No workspaces available. Create one to start research.")
            .key("new-research-workspace-warning")
            .min_w(0.0)
            .fade_truncate()
            .font(ui_font(13.0, 500.0))
            .color(theme.color("#dca15f"))
    });
    let mut ribbon = row()
        .key("new-research-ribbon")
        .transition(
            Transition::asymmetric(
                Transition::none(),
                Transition::offset(0.0, 48.0).combined(Transition::opacity()),
            )
            .hold_layout(),
        )
        .w_full()
        .h(48.0)
        .pl(8.0)
        .pr(12.0)
        .pt(4.0)
        .pb(12.0)
        .center_y()
        .gap(2.0)
        .corners([18.0, 18.0, 0.0, 0.0])
        .continuous_corners()
        .fill(theme.composer_ribbon_surface())
        .border_sides([1.0, 1.0, 0.0, 1.0], theme.color("#2a2a2a"))
        .children(workspace_warning)
        .children(model_control)
        .children(
            show_draft_controls
                .then(|| draft_capacity_control(state, theme))
                .flatten(),
        )
        .children(session_swarm_limit_control(state, theme))
        .child(time_left_control(state, theme));
    if crate::extensions_view::goal_mode_enabled(state)
        || state.active_session.is_some()
        || state.session_busy
    {
        let goal_mode = state
            .active_session
            .as_ref()
            .map_or(state.new_research_goal_mode, |detail| detail.goal.is_some());
        let mut goal_control = row()
            .key("new-research-goal-control")
            .role("button")
            .label(if goal_mode {
                "Goal Mode on"
            } else {
                "Goal Mode off"
            })
            .size(32.0, 32.0)
            .justify_center()
            .center_y()
            .radius(8.0)
            .continuous_corners()
            .disabled(!show_draft_controls)
            .fill(if goal_mode {
                theme.color("#303030")
            } else {
                Color::TRANSPARENT
            })
            .child(icon(&TARGET, 15.0).color(theme.color(if goal_mode {
                "#eeeeee"
            } else {
                "#a0a0a0"
            })))
            .child(if goal_mode {
                ribbon_status_hexagon("new-research-goal-indicator", theme)
            } else {
                el().size(0.0, 0.0)
            });
        if show_draft_controls {
            goal_control =
                goal_control
                    .hover(theme.color("#303030"))
                    .on_press(|state: &mut State| {
                        state.new_research_goal_mode = !state.new_research_goal_mode;
                    });
        }
        ribbon = ribbon.child(el().grow(1.0).min_w(0.0)).child(goal_control);
    }
    let transcript = session_transcript(state, theme);
    let show_transcript = transcript_visible(state);
    let mut composer_stack = col()
        .key("new-research-composer-stack")
        .w_full()
        .max_w(750.0)
        .self_center();
    if let Some(coverage) = crate::session_coverage::view(state, theme) {
        composer_stack = composer_stack.child(coverage);
    }
    if let Some(question) = crate::session_questions::view(state, theme) {
        composer_stack = composer_stack.child(question);
    } else {
        if show_ribbon {
            composer_stack = composer_stack.child(col().w_full().px(20.0).child(ribbon));
        }
        composer_stack = composer_stack.child(composer);
    }
    let root = col()
        .key("new-research-view")
        .min_w(0.0)
        .w_full()
        .h_full()
        .min_h(0.0)
        .clip_rounded(0.0);
    if show_transcript {
        let scroll_watch = state.session_scroll.clone();
        root.child(
            col()
                .key("session-transcript-scroll")
                .w_full()
                .h_full()
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .scroll_edge_fade(16.0)
                .on_scroll_offset(move |position| scroll_watch.watch_scroll(position))
                .on_wheel(|state: &mut State, event, tx| state.session_scroll.wheel(event, tx))
                .child(
                    col()
                        .w_full()
                        .px(20.0)
                        .child(transcript.pb(24.0 + composer_height + 6.0)),
                ),
        )
        .child(
            col()
                .key("session-composer-overlay")
                .pin(Some(0.0), None, Some(0.0), Some(6.0))
                .px(20.0)
                // Keep the fade and controls in local tree order across remounts.
                .child(
                    col()
                        .key("session-composer-background")
                        .pin(Some(0.0), Some(-24.0), Some(0.0), Some(-6.0))
                        .occludes(false)
                        .inert()
                        .child(
                            el().key("session-composer-fade")
                                .w_full()
                                .h(24.0)
                                .gradient(
                                    theme.content_surface_background().alpha(0.0),
                                    theme.content_surface_background(),
                                )
                                .occludes(false),
                        )
                        .child(
                            el().w_full()
                                .grow(1.0)
                                .fill(theme.content_surface_background())
                                .occludes(false),
                        ),
                )
                .child(composer_stack),
        )
    } else {
        root.px(20.0)
            .pb(6.0)
            .child(new_research_setup(state, theme, available_width))
            .child(composer_stack)
    }
}

pub(crate) fn session_transcript(state: &State, theme: ThemeStyle<'_>) -> El {
    let mut transcript = col()
        .key("session-transcript")
        .w_full()
        .max_w(750.0)
        .self_center()
        .gap(14.0)
        .px(14.0)
        .pt(22.0)
        .pb(24.0);

    if let Some(detail) = &state.active_session {
        if detail.first_turn_number > 1 {
            transcript = transcript.child(
                text(format!(
                    "Showing recent activity from turn {}. Earlier turns remain saved.",
                    detail.first_turn_number
                ))
                .key("session-earlier-activity")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#888888"))
                .wrap(),
            );
        }
        for (index, message) in detail.messages.iter().enumerate() {
            let user = message.role == SessionRole::User as i32;

            if !user {
                let expanded = state.session_work_expanded.contains(&index);
                transcript = transcript.child(work_header(
                    format!("session-work-header-{index}"),
                    index,
                    message.duration_ms,
                    false,
                    expanded,
                    theme,
                ));
                if expanded && message.reasoning_summaries.is_empty() {
                    transcript = transcript.child(transcript_reasoning(
                        "No reasoning summary was received for this turn.".to_owned(),
                        format!("session-reasoning-unavailable-{index}"),
                        false,
                        theme,
                    ));
                }
                if expanded {
                    let mut summaries = message.reasoning_summaries.iter().enumerate().peekable();
                    let mut commentary = message.commentary.iter().enumerate().peekable();
                    let mut grouped_through = 0;
                    for position in 0..=message.tools.len() {
                        while summaries.peek().is_some_and(|(_, summary)| {
                            summary.after_tool_count as usize == position
                        }) {
                            if let Some((summary_index, summary)) = summaries.next() {
                                transcript = transcript.child(transcript_reasoning(
                                    summary.text.clone(),
                                    format!("session-reasoning-{index}-{summary_index}"),
                                    false,
                                    theme,
                                ));
                            }
                        }
                        while commentary
                            .peek()
                            .is_some_and(|(_, item)| item.after_tool_count as usize == position)
                        {
                            if let Some((commentary_index, item)) = commentary.next() {
                                transcript = transcript.child(transcript_message(
                                    format!("session-commentary-{index}-{commentary_index}"),
                                    item.text.clone(),
                                    false,
                                    false,
                                    theme,
                                ));
                            }
                        }
                        if position >= grouped_through
                            && let Some(tool) = message.tools.get(position)
                        {
                            let mut end = position + 1;
                            if series_tool(tool) {
                                while let Some(next) = message.tools.get(end) {
                                    if !series_tool(next)
                                        || next.agent_role != tool.agent_role
                                        || message
                                            .reasoning_summaries
                                            .iter()
                                            .any(|item| item.after_tool_count as usize == end)
                                        || message
                                            .commentary
                                            .iter()
                                            .any(|item| item.after_tool_count as usize == end)
                                    {
                                        break;
                                    }
                                    end += 1;
                                }
                            }
                            let series: Vec<_> = message.tools[position..end].iter().collect();
                            transcript = transcript
                                .child(transcript_tool_series(&series, false, true, state, theme));
                            grouped_through = end;
                        }
                    }
                }
            }
            if user {
                transcript = transcript.child(sent_session_message(
                    format!("session-message-{index}"),
                    message.text.clone(),
                    message.completed_at_ms,
                    theme,
                    state,
                ));
            } else {
                let response = transcript_message(
                    format!("session-message-{index}"),
                    message.text.clone(),
                    false,
                    false,
                    theme,
                );
                let footer_key = format!("session-response-footer-{index}");
                transcript = transcript.child(
                    response_with_footer(
                        response,
                        footer_key,
                        message.text.clone(),
                        message.completed_at_ms,
                        state,
                        theme,
                    )
                    .key(format!("session-response-{index}")),
                );
            }
        }
        if !state.session_busy
            && let Some(goal) = &detail.goal
        {
            let status = match GoalStatus::try_from(goal.status) {
                Ok(GoalStatus::Complete) => Some(("Goal completed".to_owned(), "#b8b8b8")),
                Ok(GoalStatus::Waiting) => Some((
                    format!("Goal waiting for: {}", goal.required_state),
                    "#dca15f",
                )),
                Ok(GoalStatus::Paused)
                    if goal.max_turns != 0 && goal.turns_used >= goal.max_turns =>
                {
                    Some(("Goal paused at the max turns limit.".to_owned(), "#dca15f"))
                }
                Ok(GoalStatus::Paused)
                    if goal.max_duration_minutes != 0
                        && goal.active_ms >= goal.max_duration_minutes.saturating_mul(60_000) =>
                {
                    Some((
                        "Goal paused at the max duration limit.".to_owned(),
                        "#dca15f",
                    ))
                }
                Ok(GoalStatus::Paused) => Some((
                    "Goal paused. Send a message to continue.".to_owned(),
                    "#dca15f",
                )),
                _ => None,
            };
            if let Some((label, color)) = status {
                transcript = transcript.child(
                    text(label)
                        .key("session-goal-status")
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color(color))
                        .wrap(),
                );
            }
        }
    }
    if let Some(prompt) = &state.session_pending_prompt {
        transcript = transcript.child(sent_session_message(
            "session-pending-message".to_owned(),
            prompt.clone(),
            state.session_pending_prompt_at_ms,
            theme,
            state,
        ));
    }
    for (index, (message, at_ms)) in state.session_steering_messages.iter().enumerate() {
        transcript = transcript.child(sent_session_message(
            format!("session-steering-message-{index}"),
            message.clone(),
            *at_ms,
            theme,
            state,
        ));
    }
    let role_busy = state.session_role_busy();
    let role_live_events = state
        .session_live_events
        .iter()
        .any(|event| event.subagent_id.is_empty());
    let role_working = role_busy || (state.session_busy && role_live_events);
    if role_busy || role_live_events {
        transcript = transcript.child(work_header(
            "session-current-work-header".to_owned(),
            state
                .active_session
                .as_ref()
                .map_or(0, |detail| detail.messages.len()),
            state.session_role_live_ms(),
            role_working,
            !role_working
                && state.session_work_expanded.contains(
                    &state
                        .active_session
                        .as_ref()
                        .map_or(0, |detail| detail.messages.len()),
                ),
            theme,
        ));
        if role_working
            || state.session_work_expanded.contains(
                &state
                    .active_session
                    .as_ref()
                    .map_or(0, |detail| detail.messages.len()),
            )
        {
            let mut grouped_through = 0;
            for (index, event) in state.session_live_events.iter().enumerate() {
                if index < grouped_through {
                    continue;
                }
                if !event.subagent_id.is_empty() {
                    continue;
                }

                match SessionStreamKind::try_from(event.kind) {
                    Ok(SessionStreamKind::ReasoningDelta) => {
                        transcript = transcript.child(transcript_reasoning(
                            event.text.clone(),
                            format!("session-live-reasoning-{index}"),
                            true,
                            theme,
                        ));
                    }
                    Ok(SessionStreamKind::MessageDelta) => {
                        transcript = transcript.child(transcript_message(
                            format!("session-live-message-{index}"),
                            event.text.clone(),
                            false,
                            true,
                            theme,
                        ));
                    }
                    Ok(SessionStreamKind::ToolStarted | SessionStreamKind::ToolFinished) => {
                        if let Some(tool) = &event.tool {
                            let mut end = index + 1;
                            if series_tool(tool) {
                                while let Some(next) = state.session_live_events.get(end) {
                                    if !matches!(
                                        SessionStreamKind::try_from(next.kind),
                                        Ok(SessionStreamKind::ToolStarted
                                            | SessionStreamKind::ToolFinished)
                                    ) || next.tool.as_ref().is_none_or(|next_tool| {
                                        !series_tool(next_tool)
                                            || next_tool.agent_role != tool.agent_role
                                            || !next.subagent_id.is_empty()
                                    }) {
                                        break;
                                    }
                                    end += 1;
                                }
                            }
                            let series: Vec<_> = state.session_live_events[index..end]
                                .iter()
                                .filter_map(|item| item.tool.as_ref())
                                .collect();
                            let active = state.session_live_events[index..end]
                                .iter()
                                .any(|item| item.kind == SessionStreamKind::ToolStarted as i32);
                            transcript = transcript.child(transcript_tool_series(
                                &series, active, false, state, theme,
                            ));
                            grouped_through = end;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if !state.session_error.is_empty() {
        transcript = transcript.child(
            text(state.session_error.clone())
                .key("session-error")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676"))
                .wrap(),
        );
    }
    if state.session_busy && state.session_stop_pending {
        let mut panel = col().w_full().gap(8.0).child(
            text("Some assignments have not confirmed termination. Close this stopped turn after their leases expire to fence Beale access and record interrupted outcomes. Check external VMs or containers separately; this cannot prove their processes exited.")
                .font(ui_font(12.0, 400.0))
                .color(theme.color("#969696"))
                .wrap(),
        );
        if !state.session_stopping {
            panel = panel.child(
                crate::design::primary_button("Close stopped turn", theme)
                    .key("session-settle-stop")
                    .on_press(crate::settle_stopped_session_turn),
            );
        }
        transcript = transcript.child(panel);
    }
    if let Some(recovery) = crate::session_recovery::view(state, theme) {
        transcript = transcript.child(recovery);
    }
    transcript
}

#[cfg(test)]
mod tests {
    #[test]
    fn sleep_countdown_uses_the_saved_deadline_and_shows_polling_and_pending_phases() {
        let tool = SessionToolSummary {
            id: "sleep-example".into(),
            name: "swarm_sleep".into(),
            summary: "Sleep for 180s with reason: Waiting for example results".into(),
            ..Default::default()
        };
        let mut sleep = beale_contracts::v1::SessionSleepState {
            tool_id: tool.id.clone(),
            deadline_ms: 181_000,
            phase: "waiting".into(),
        };
        assert_eq!(
            super::sleep_tool_label(&tool, true, Some(&sleep), 1000),
            "Sleeping for 3m 0s with reason: Waiting for example results"
        );
        assert_eq!(
            super::sleep_tool_label(&tool, true, Some(&sleep), 120_001),
            "Sleeping for 1m 1s with reason: Waiting for example results"
        );
        sleep.phase = "polling".into();
        assert_eq!(
            super::sleep_tool_label(&tool, true, Some(&sleep), 181_001),
            "Sleeping for 0s with reason: Waiting for example results · polling"
        );
        sleep.phase = "pending".into();
        assert_eq!(
            super::sleep_tool_label(&tool, true, Some(&sleep), 181_001),
            "Running pending commands with reason: Waiting for example results"
        );
        assert!(
            !super::sleep_tool_label(&tool, false, Some(&sleep), 181_001).contains("Sleeping for")
        );
        assert!(!super::series_tool(&tool));
        sleep.phase = "urgent".into();
        assert_eq!(
            super::sleep_tool_label(&tool, true, Some(&sleep), 181_001),
            "Woken by urgent message with reason: Waiting for example results"
        );
    }
    #[test]
    fn sleep_details_include_complete_polling_scripts_and_ordered_pending_commands() {
        let details = super::format_sleep_details(r#"{"reason":"Waiting for example files","duration_seconds":30,"polling":{"command":{"command":"test -f 'example.txt'\nexit $?","shell":"sh"},"interval_seconds":2},"pending_commands":[{"command":"cat 'example.txt'","shell":"sh"}]}"#).unwrap();
        for expected in [
            "Waiting for example files",
            "Duration: 30 seconds",
            "Poll every 2 seconds",
            "test -f 'example.txt'\nexit $?",
            "Pending command 1:",
            "cat 'example.txt'",
        ] {
            assert!(details.contains(expected), "missing {expected}");
        }
    }
    use super::{
        ComputePurpose, MenuSection, SwarmConfiguration, active_agent_count, capacity_label,
        choices, combined_tool_series_label, compute_menu_items, has_configured_provider,
        is_web_link, normalize_positive_limit, options, reconcile_compute_selections,
        response_clock, response_time, select_compute_cluster, select_swarm_configuration,
        selected_model, series_tool, swarm_enabled, swarm_menu_items, time_left_shorthand,
        time_left_value, time_left_value_at, time_limit_label, tool_single_label, work_duration,
    };
    use crate::{AuthStatus, Provider, State, view, visual_preview};
    use beale_contracts::v1::{CustomProvider, ModelEntry, SessionToolSummary};
    use rune::{Env, Runtime, TextEdit};

    #[test]
    fn session_scrollbar_stays_at_the_content_edge_and_composer_overlays_the_viewport() {
        for (width, sidenav) in [
            (640.0, true),
            (840.0, false),
            (840.0, true),
            (1440.0, false),
            (1440.0, true),
        ] {
            let mut state = visual_preview::fixture("session");
            state.session_sidenav_visible = sidenav;
            state.active_session.as_mut().unwrap().messages[1].text =
                (0..40).map(|index| format!("Example paragraph {index} keeps the synthetic session long enough to scroll.")).collect::<Vec<_>>().join("\n\n");
            let mut runtime = Runtime::new(state, view, (width, 960.0), Env::new(true, 1.0));
            runtime.set_system_reduced_motion(true);
            for _ in 0..8 {
                runtime.frame(0.05);
            }
            let area = runtime.presented("session-content-area").unwrap().0;
            let viewport = runtime.presented("session-transcript-scroll").unwrap().0;
            let bar = runtime.presented("session-transcript-scrollbar").unwrap().0;
            let composer = runtime.presented("new-research-composer-stack").unwrap().0;
            let footer = runtime.presented("session-response-footer-1").unwrap().0;
            assert!((bar[0] + bar[2] - area[0] - area[2]).abs() < 1.0);
            assert!((bar[1] - viewport[1]).abs() < 1.0);
            assert!((bar[3] - viewport[3]).abs() < 1.0);
            assert!(viewport[1] + viewport[3] >= composer[1] + composer[3]);
            assert!(composer[1] < viewport[1] + viewport[3] - 20.0);
            assert!(
                footer[1] + footer[3] <= composer[1] - 20.0,
                "footer {footer:?} overlaps composer {composer:?} at width {width}"
            );
            let position = runtime.state.session_scroll.position();
            assert!(position.max[1] > 48.0);
            assert!((position.offset[1] - position.max[1]).abs() < 1.0);
            assert!(runtime.state.session_scroll.overflow_opacity().get() > 0.99);
            runtime.update(|_, tx| {
                tx.scroll_to_y("session-transcript-scroll", position.max[1] - 48.0)
            });
            for _ in 0..8 {
                runtime.frame(0.05);
            }
            let moved_footer = runtime.presented("session-response-footer-1").unwrap().0;
            assert!(moved_footer[1] > footer[1] + 40.0);
            assert!(moved_footer[1] + moved_footer[3] > composer[1]);
            assert_eq!(
                runtime.presented("new-research-composer-stack").unwrap().0,
                composer
            );
            if sidenav && width >= 840.0 {
                let slot = runtime.presented("session-sidenav-slot").unwrap().0;
                assert!(viewport[0] + viewport[2] <= slot[0] + 1.0);
                assert!(bar[0] >= slot[0] + slot[2] - 12.0 - 1.0);
            }
            let before_arrow = runtime.state.session_scroll.offset_y();
            let (x, y) = runtime.find("session-transcript-scroll-up").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            for _ in 0..8 {
                runtime.frame(0.05);
            }
            assert!(runtime.state.session_scroll.offset_y() < before_arrow - 40.0);
            runtime.update(|_, tx| tx.scroll_to_y("session-transcript-scroll", f32::MAX));
            for _ in 0..8 {
                runtime.frame(0.05);
            }
            runtime.update(|state, _| {
                state.new_research_prompt = TextEdit::new("Example composer line\n".repeat(7));
            });
            for _ in 0..8 {
                runtime.frame(0.05);
            }
            let grown_composer = runtime.presented("new-research-composer-stack").unwrap().0;
            let final_footer = runtime.presented("session-response-footer-1").unwrap().0;
            assert!(grown_composer[3] > composer[3] + 20.0);
            assert!(final_footer[1] + final_footer[3] <= grown_composer[1] - 20.0);
        }
    }

    #[test]
    fn session_scrollbar_is_hidden_when_the_transcript_fits() {
        let mut state = visual_preview::fixture("session");
        state.session_sidenav_visible = false;
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        for _ in 0..8 {
            runtime.frame(0.05);
        }
        assert!(runtime.state.session_scroll.position().max[1] <= 1.0);
        assert_eq!(runtime.state.session_scroll.overflow_opacity().get(), 0.0);
    }

    #[test]
    fn response_clock_uses_short_local_time() {
        assert_eq!(response_clock(0, 0), "12:00a");
        assert_eq!(response_clock(3, 30), "3:30a");
        assert_eq!(response_clock(12, 0), "12:00p");
        assert_eq!(response_clock(15, 30), "3:30p");
        assert_eq!(response_time(0), None);
    }

    #[test]
    fn sent_session_message_footer_sits_below_and_right_aligned() {
        for width in [840.0, 1440.0] {
            for content in [
                "Example message".to_owned(),
                "Example message with enough content to wrap across several lines. ".repeat(4),
            ] {
                let mut state = visual_preview::fixture("session");
                state.active_session.as_mut().unwrap().messages[0].text = content;
                let mut runtime = Runtime::new(state, view, (width, 960.0), Env::new(true, 1.0));
                runtime.frame(0.0);
                let bubble = runtime.presented("session-message-0-bubble").unwrap().0;
                let header = runtime
                    .presented("session-message-0-participants")
                    .unwrap()
                    .0;
                let body = runtime.presented("session-message-0-text").unwrap().0;
                let footer = runtime.presented("session-message-0-footer").unwrap().0;
                assert!(header[1] + header[3] <= body[1]);
                assert!((header[1] - bubble[1] - 16.0).abs() < 2.0);
                assert!((bubble[1] + bubble[3] - body[1] - body[3] - 16.0).abs() < 2.0);
                assert!((bubble[0] + bubble[2] - footer[0] - footer[2]).abs() < 2.0);
                assert!((footer[1] - bubble[1] - bubble[3] - 10.0).abs() < 2.0);
                assert!(runtime.find("session-message-0-footer-copy").is_some());
                assert!(runtime.find("session-message-0-footer-time").is_some());
                assert!(runtime.find("session-response-footer-1-copy").is_some());
                assert!(runtime.find("session-response-footer-1-time").is_some());
            }
        }
    }

    #[test]
    fn pending_and_steering_messages_have_metadata_and_unknown_times_stay_hidden() {
        let mut state = visual_preview::fixture("session");
        state.active_session.as_mut().unwrap().messages[0].completed_at_ms = 0;
        state.session_pending_prompt = Some("Example pending prompt".into());
        state.session_pending_prompt_at_ms = 1_800_000_000_000;
        state
            .session_steering_messages
            .push(("Example direction".into(), 1_800_000_001_000));
        let mut runtime = Runtime::new(state, view, (1440.0, 960.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-message-0-footer-copy").is_some());
        assert!(runtime.find("session-message-0-footer-time").is_none());
        for key in ["session-pending-message", "session-steering-message-0"] {
            assert!(runtime.find(&format!("{key}-participants")).is_some());
            assert!(runtime.find(&format!("{key}-footer-copy")).is_some());
            assert!(runtime.find(&format!("{key}-footer-time")).is_some());
        }
    }

    #[test]
    fn sent_and_response_messages_reserve_equal_following_gaps() {
        for width in [840.0, 1440.0] {
            let mut state = visual_preview::fixture("session");
            let detail = state.active_session.as_mut().unwrap();
            detail.messages[1].text = "Example response.".into();
            let mut follow_up = detail.messages[0].clone();
            follow_up.text = "Example follow-up message.".into();
            detail.messages.push(follow_up);
            let mut runtime = Runtime::new(state, view, (width, 960.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let sent = runtime.presented("session-message-0-bubble").unwrap().0;
            let worked = runtime.presented("session-work-header-1-label").unwrap().0;
            let response = runtime.presented("session-message-1").unwrap().0;
            let follow_up = runtime.presented("session-message-2-bubble").unwrap().0;
            let sent_gap = worked[1] - sent[1] - sent[3];
            let response_gap = follow_up[1] - response[1] - response[3];
            assert!(
                (sent_gap - response_gap).abs() < 1.0,
                "sent gap {sent_gap} differs from response gap {response_gap}"
            );
            for footer in ["session-message-0-footer", "session-response-footer-1"] {
                assert!(runtime.presented(&format!("{footer}-cover")).is_some());
            }
        }
    }

    #[test]
    fn message_footers_reveal_on_hover_without_moving_the_transcript() {
        for width in [840.0, 1440.0] {
            let state = visual_preview::fixture("session");
            let mut runtime = Runtime::new(state, view, (width, 960.0), Env::new(true, 1.0));
            runtime.set_system_reduced_motion(true);
            runtime.frame(0.0);
            let footers = ["session-message-0-footer", "session-response-footer-1"];
            let tracked = [
                "session-message-0-bubble",
                "session-message-0-footer",
                "session-work-header-1",
                "session-message-1",
                "session-response-footer-1",
            ];
            let resting = tracked.map(|key| runtime.presented(key).unwrap().0);
            let footer_hidden = |runtime: &Runtime<State>, footer: &str| {
                runtime.presented(&format!("{footer}-cover")).is_some()
            };
            for footer in footers {
                assert!(footer_hidden(&runtime, footer));
                assert_eq!(
                    runtime.presented(&format!("{footer}-cover")).unwrap().0,
                    runtime.presented(footer).unwrap().0
                );
            }
            for (message, footer) in [
                ("session-message-0-text", footers[0]),
                ("session-message-1", footers[1]),
            ] {
                let (x, y) = runtime.find(message).unwrap();
                runtime.pointer_move(x, y);
                runtime.frame(0.1);
                runtime.frame(0.0);
                assert!(!footer_hidden(&runtime, footer));
                let other = if footer == footers[0] {
                    footers[1]
                } else {
                    footers[0]
                };
                assert!(footer_hidden(&runtime, other));
                assert_eq!(
                    tracked.map(|key| runtime.presented(key).unwrap().0),
                    resting
                );
                let (x, y) = runtime.find(&format!("{footer}-copy")).unwrap();
                runtime.pointer_move(x, y);
                runtime.frame(0.1);
                runtime.frame(0.0);
                assert!(!footer_hidden(&runtime, footer));
                runtime.pointer_leave();
                runtime.frame(0.1);
                runtime.frame(0.0);
                assert!(footer_hidden(&runtime, footer));
                assert_eq!(
                    tracked.map(|key| runtime.presented(key).unwrap().0),
                    resting
                );
            }
            runtime.update(|_, tx| tx.focus("session-message-0-footer-copy", true));
            runtime.frame(0.1);
            runtime.frame(0.0);
            assert!(!footer_hidden(&runtime, footers[0]));
            runtime.update(|_, tx| tx.focus("new-research-composer-input", true));
            runtime.frame(0.1);
            runtime.frame(0.0);
            assert!(footer_hidden(&runtime, footers[0]));
            assert_eq!(
                tracked.map(|key| runtime.presented(key).unwrap().0),
                resting
            );
        }
    }

    fn compute_fixture() -> State {
        use crate::hive_inventory::{Cluster, Member, MemberId, WorkspaceScope};
        let mut state = swarm_fixture(true, true);
        state.new_research_swarm = SwarmConfiguration::Subagents;
        let workspace = state.workspaces[0].id.clone();
        let other = state.workspaces[1].id.clone();
        state.fleet.inventory_view.inventory.clusters = [
            ("Example Shared", true, vec![]),
            ("Example Selected", false, vec![workspace]),
            ("Example Other", false, vec![other]),
            ("Example Disabled", false, vec![]),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (name, all_workspaces, workspace_ids))| Cluster {
            id: uuid::Uuid::from_u128(index as u128 + 1),
            name: name.into(),
            members: vec![Member {
                id: MemberId::Server { id: "local".into() },
                label: "Example Server".into(),
            }],
            workspace_scope: WorkspaceScope {
                all_workspaces,
                workspace_ids,
            },
        })
        .collect();
        state
    }

    fn swarm_fixture(enabled: bool, all_workspaces: bool) -> State {
        let mut state = visual_preview::fixture("research");
        state.features.push(crate::extensions_view::FeatureEntry {
            id: beale_contracts::swarm::FEATURE_ID.into(),
            name: "Swarm".into(),
            description: String::new(),
            enabled,
            has_prompt_extension: true,
            min_tool_count: 0,
            max_tool_count: 0,
            workspace_ids: Vec::new(),
            all_workspaces,
        });
        state
    }

    #[test]
    fn swarm_selector_respects_feature_enablement_and_workspace_scope() {
        let mut state = swarm_fixture(false, true);
        assert!(!swarm_enabled(&state));
        assert!(swarm_menu_items(&state).is_empty());
        select_swarm_configuration(&mut state, "subagents");
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("new-research-swarm-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.state.selection_menu.is_none());

        let mut state = swarm_fixture(true, false);
        assert!(!swarm_enabled(&state));
        state.features.last_mut().unwrap().workspace_ids = vec![state.workspaces[1].id.clone()];
        assert!(!swarm_enabled(&state));
        state.features.last_mut().unwrap().workspace_ids = vec![state.workspaces[0].id.clone()];
        assert!(swarm_enabled(&state));
        assert_eq!(swarm_menu_items(&state).len(), 3);
        assert_eq!(swarm_menu_items(&state)[0].label, "None");
        assert!(swarm_menu_items(&state)[0].selected);
        assert_eq!(swarm_menu_items(&state)[1].label, "Classic Subagents");
        select_swarm_configuration(&mut state, "future-configuration");
        assert_eq!(state.new_research_swarm, SwarmConfiguration::None);
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("new-research-swarm-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("selection-menu-item-0").is_some());
        assert!(runtime.find("selection-menu-item-1").is_some());
        assert!(runtime.find("selection-menu-item-2").is_some());
        assert!(runtime.find("selection-menu-item-3").is_none());
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(2.0);
        assert!(runtime.state.selection_menu.is_none());
        assert_eq!(
            runtime.state.new_research_swarm,
            SwarmConfiguration::Subagents
        );
    }

    #[test]
    fn active_swarm_composer_offers_direction_beside_stop() {
        let mut state = swarm_fixture(true, true);
        state.new_research_swarm = SwarmConfiguration::Subagents;
        state.session_busy = true;
        state.session_stop_id = Some(uuid::Uuid::new_v4().to_string());
        state.new_research_prompt = TextEdit::new("Inspect another example boundary");
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-steer").is_some());
        assert!(runtime.find("new-research-stop").is_some());
        runtime.state.new_research_swarm = SwarmConfiguration::None;
        runtime.frame(1.0);
        assert!(runtime.find("new-research-steer").is_none());
    }

    #[test]
    fn goal_icon_toggles_without_a_menu_or_repeat_control() {
        let state = visual_preview::fixture("research");
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-repeat-control").is_none());
        let ribbon = runtime.presented("new-research-ribbon").unwrap().0;
        let goal = runtime.presented("new-research-goal-control").unwrap().0;
        assert!((goal[0] + goal[2] + 12.0 - ribbon[0] - ribbon[2]).abs() < 1.0);
        let (x, y) = runtime.find("new-research-goal-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.state.new_research_goal_mode);
        assert!(runtime.state.selection_menu.is_none());
        assert!(runtime.find("goal-mode-max-turns").is_none());
        assert!(runtime.find("goal-mode-max-duration").is_none());
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(2.0);
        assert!(!runtime.state.new_research_goal_mode);
    }

    #[test]
    fn session_goal_toggle_shows_saved_mode_and_stays_locked_between_turns() {
        for width in [840.0, 1440.0] {
            for busy in [false, true] {
                for goal_mode in [false, true] {
                    let mut state = visual_preview::fixture("session");
                    state.session_busy = busy;
                    state.new_research_goal_mode = !goal_mode;
                    state.active_session.as_mut().unwrap().goal = goal_mode.then(Default::default);
                    let mut runtime =
                        Runtime::new(state, view, (width, 960.0), Env::new(true, 1.0));
                    runtime.set_system_reduced_motion(true);
                    for _ in 0..8 {
                        runtime.frame(0.05);
                    }
                    let ribbon = runtime.presented("new-research-ribbon").unwrap().0;
                    let goal = runtime.presented("new-research-goal-control").unwrap().0;
                    assert!((goal[0] + goal[2] + 12.0 - ribbon[0] - ribbon[2]).abs() < 1.0);
                    assert_eq!(
                        runtime.find("new-research-goal-indicator").is_some(),
                        goal_mode
                    );
                    runtime.pointer_down(goal[0] + goal[2] / 2.0, goal[1] + goal[3] / 2.0);
                    runtime.pointer_up(goal[0] + goal[2] / 2.0, goal[1] + goal[3] / 2.0);
                    runtime.frame(0.05);
                    assert_eq!(runtime.state.new_research_goal_mode, !goal_mode);
                    assert_eq!(
                        runtime
                            .state
                            .active_session
                            .as_ref()
                            .unwrap()
                            .goal
                            .is_some(),
                        goal_mode
                    );
                }
            }
        }
    }

    #[test]
    fn compute_fields_follow_swarm_configuration() {
        let mut state = compute_fixture();
        state.new_research_swarm = SwarmConfiguration::None;
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.enable_key_warnings();
        runtime.frame(0.0);
        assert!(runtime.find(ComputePurpose::Agent.key()).is_some());
        assert!(runtime.find("new-research-capacity-control").is_none());
        assert!(runtime.find("new-research-time-left-control").is_some());
        assert!(runtime.find("new-research-workspace-control").is_none());
        assert!(runtime.find(ComputePurpose::Lead.key()).is_none());
        assert!(runtime.find(ComputePurpose::Discovery.key()).is_none());
        assert!(runtime.find(ComputePurpose::Validation.key()).is_none());

        runtime.update(|state, _| state.new_research_swarm = SwarmConfiguration::Subagents);
        runtime.frame(1.0);
        assert!(runtime.find(ComputePurpose::Agent.key()).is_none());
        assert!(runtime.find("new-research-capacity-control").is_some());
        assert!(
            runtime.find("new-research-capacity-control").unwrap().0
                < runtime.find("new-research-time-left-control").unwrap().0
        );
        for purpose in [
            ComputePurpose::Lead,
            ComputePurpose::Discovery,
            ComputePurpose::Validation,
        ] {
            assert!(runtime.find(purpose.key()).is_some());
        }

        runtime.update(|state, _| state.new_research_swarm = SwarmConfiguration::Oai948);
        runtime.frame(0.0);
        assert!(runtime.find("new-research-phase-control").is_some());
        for purpose in [
            ComputePurpose::Lead,
            ComputePurpose::Discovery,
            ComputePurpose::Validation,
        ] {
            assert!(runtime.find(purpose.key()).is_some());
        }
        runtime.update(|state, _| state.features.last_mut().unwrap().enabled = false);
        runtime.frame(0.0);
        assert!(runtime.find(ComputePurpose::Agent.key()).is_some());
        assert!(runtime.find(ComputePurpose::Lead.key()).is_none());
        assert!(runtime.find("new-research-capacity-control").is_none());
        assert!(runtime.find("new-research-time-left-control").is_some());
        assert!(runtime.find("new-research-phase-control").is_none());
        assert!(
            runtime.key_warnings().unwrap().is_empty(),
            "{:?}",
            runtime.key_warnings()
        );
    }

    #[test]
    fn ribbon_limits_open_draft_inputs_and_use_compact_time() {
        assert_eq!(time_left_shorthand(58), "58s");
        assert_eq!(time_left_shorthand(0), "0s");
        assert_eq!(time_left_shorthand(60), "1m");
        assert_eq!(time_left_shorthand(66), "1m 6s");
        assert_eq!(time_left_shorthand(8_280), "2h 18m");
        assert_eq!(time_left_shorthand(4 * 86_400), "96h");
        let state = compute_fixture();
        assert_eq!(time_left_value(&state), "∞");
        assert_eq!(time_limit_label(&state), "Untimed");
        assert_eq!(
            crate::parse_swarm_limit(&state.new_research_swarm_max_agents.text),
            Some(0)
        );
        assert_eq!(capacity_label(0), "∞ Agents");
        assert_eq!(capacity_label(8), "8 Agents");
        assert_eq!(active_agent_count(&state), 0);
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("new-research-capacity-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("new-research-capacity-input").is_some());
        let mut runtime = Runtime::new(
            compute_fixture(),
            view,
            (1040.0, 720.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("new-research-time-left-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("new-research-time-limit").is_some());
    }

    #[test]
    fn ribbon_tracks_live_workers_and_keeps_the_configured_time_limit() {
        let mut state = visual_preview::fixture("session-activity");
        state.session_live_events.clear();
        state.session_busy = true;
        let detail = state.active_session.as_mut().unwrap();
        detail.time_limit_minutes = 90;
        detail.time_limit_soft_ms = 5_401_000;
        detail.subagents = [
            "active",
            "queued",
            "completed",
            "dispatching",
            "stopping",
            "uncertain",
            "cancelled",
        ]
        .into_iter()
        .enumerate()
        .map(
            |(index, status)| beale_contracts::v1::SessionSubagentSummary {
                id: format!("agent-example-{index}"),
                status: status.into(),
                ..Default::default()
            },
        )
        .collect();
        assert_eq!(active_agent_count(&state), 5); // Main plus four admitted workers.
        assert_eq!(time_limit_label(&state), "1h 30m Limit");
        assert_eq!(time_left_value_at(&state, 3_602_000), "29m 59s");
        assert_eq!(time_left_value_at(&state, 5_401_001), "0s");
        state
            .session_live_events
            .push(beale_contracts::v1::SessionStreamEvent {
                subagent: Some(beale_contracts::v1::SessionSubagentSummary {
                    id: "agent-example-0".into(),
                    status: "completed".into(),
                    ..Default::default()
                }),
                ..Default::default()
            });
        assert_eq!(active_agent_count(&state), 4);
        state.session_busy = false;
        assert_eq!(active_agent_count(&state), 3);
        assert_eq!(time_limit_label(&state), "1h 30m Limit");
        state.active_session = None;
        state.new_research_time_limit_minutes = TextEdit::new("10");
        assert_eq!(time_limit_label(&state), "10m Limit");
        assert_eq!(time_left_value(&state), "10m");
        assert_eq!(crate::parse_swarm_limit(" 32 "), Some(32));
        assert_eq!(crate::parse_swarm_limit("1025"), None);
        assert_eq!(crate::parse_swarm_limit("invalid"), None);
    }

    #[test]
    fn active_swarm_session_opens_numeric_limit_popup() {
        let mut state = visual_preview::fixture("session-activity");
        state.active_session.as_mut().unwrap().compute =
            Some(beale_contracts::v1::ComputeSelection {
                swarm_configuration: "subagents".into(),
                ..Default::default()
            });
        state.active_session.as_mut().unwrap().swarm_max_agents = 20;
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("session-swarm-limit-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("session-swarm-limit-input").is_some());
        assert_eq!(runtime.state.session_swarm_limit_edit.text, "20");
        runtime.update(|state, _| {
            state.session_swarm_limit_open = false;
            state.active_session.as_mut().unwrap().swarm_max_agents = 0;
        });
        runtime.frame(1.0);
        let (x, y) = runtime.find("session-swarm-limit-control").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(runtime.state.session_swarm_limit_edit.text, "");
    }

    #[test]
    fn compute_choices_filter_workspace_and_recover_from_unavailable_selections() {
        let mut state = compute_fixture();
        let shared = state.fleet.inventory_view.inventory.clusters[0].id;
        let scoped = state.fleet.inventory_view.inventory.clusters[1].id;
        let unavailable = state.fleet.inventory_view.inventory.clusters[2].id;
        for purpose in ComputePurpose::ALL {
            let items = compute_menu_items(&state, purpose);
            assert_eq!(
                items
                    .iter()
                    .map(|item| item.label.as_str())
                    .collect::<Vec<_>>(),
                ["Local Only", "Example Shared", "Example Selected"]
            );
            assert!(items[0].selected);
        }
        select_compute_cluster(&mut state, ComputePurpose::Discovery, &shared.to_string());
        select_compute_cluster(&mut state, ComputePurpose::Validation, &scoped.to_string());
        select_compute_cluster(
            &mut state,
            ComputePurpose::Discovery,
            &unavailable.to_string(),
        );
        select_compute_cluster(&mut state, ComputePurpose::Discovery, "invalid");
        assert_eq!(
            state.new_research_compute,
            [None, None, Some(shared), Some(scoped)]
        );
        let other = state.workspaces[1].id.clone();
        state.start_new_research_in_workspace(other);
        assert_eq!(state.new_research_compute, [None, None, Some(shared), None]);
        let items = compute_menu_items(&state, ComputePurpose::Validation);
        assert_eq!(
            items
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["Local Only", "Example Shared", "Example Other"]
        );
        state.fleet.inventory_view.inventory.clusters[0].name = "Example Renamed".into();
        assert_eq!(
            compute_menu_items(&state, ComputePurpose::Discovery)[1].label,
            "Example Renamed"
        );
        state.fleet.inventory_view.inventory.clusters.remove(0);
        reconcile_compute_selections(&mut state);
        assert_eq!(state.new_research_compute, [None; 4]);
        select_compute_cluster(
            &mut state,
            ComputePurpose::Discovery,
            &unavailable.to_string(),
        );
        state.fleet.inventory_view.inventory.clusters[1]
            .workspace_scope
            .workspace_ids
            .clear();
        reconcile_compute_selections(&mut state);
        assert_eq!(state.new_research_compute, [None; 4]);
        state.workspaces.clear();
        for purpose in ComputePurpose::ALL {
            let items = compute_menu_items(&state, purpose);
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].label, "Local Only");
            assert!(items[0].selected);
        }
    }

    #[test]
    fn compute_choices_filter_by_workspace_for_every_purpose() {
        let mut state = compute_fixture();
        let id = state.fleet.inventory_view.inventory.clusters[1].id;
        for purpose in ComputePurpose::ALL {
            let choices = compute_menu_items(&state, purpose);
            assert_eq!(choices[0].label, "Local Only");
            assert!(choices.iter().any(|item| item.value == id.to_string()));
            select_compute_cluster(&mut state, purpose, &id.to_string());
            assert_eq!(state.new_research_compute[purpose.index()], Some(id));
        }
        let other = state.workspaces[1].id.clone();
        state.start_new_research_in_workspace(other);
        for purpose in ComputePurpose::ALL {
            assert!(
                !compute_menu_items(&state, purpose)
                    .iter()
                    .any(|item| item.value == id.to_string())
            );
        }
    }

    #[test]
    fn compute_dropdowns_select_independent_clusters_and_local_only() {
        for width in [840.0, 1280.0] {
            let state = compute_fixture();
            let shared = state.fleet.inventory_view.inventory.clusters[0].id;
            let scoped = state.fleet.inventory_view.inventory.clusters[1].id;
            let mut runtime = Runtime::new(state, view, (width, 720.0), Env::new(true, 1.0));
            for (purpose, item, expected) in [
                (ComputePurpose::Lead, 1, [None, Some(shared), None, None]),
                (
                    ComputePurpose::Discovery,
                    1,
                    [None, Some(shared), Some(shared), None],
                ),
                (
                    ComputePurpose::Validation,
                    2,
                    [None, Some(shared), Some(shared), Some(scoped)],
                ),
                (
                    ComputePurpose::Discovery,
                    0,
                    [None, Some(shared), None, Some(scoped)],
                ),
            ] {
                runtime.frame(0.0);
                let (x, y) = runtime.find(purpose.key()).unwrap();
                runtime.pointer_down(x, y);
                runtime.pointer_up(x, y);
                runtime.frame(1.0);
                assert!(runtime.find("selection-menu-item-3").is_none());
                let (x, y) = runtime
                    .find(&format!("selection-menu-item-{item}"))
                    .unwrap();
                runtime.pointer_down(x, y);
                runtime.pointer_up(x, y);
                runtime.frame(2.0);
                assert!(runtime.state.selection_menu.is_none());
                assert_eq!(runtime.state.new_research_compute, expected);
                assert!(compute_menu_items(&runtime.state, purpose)[item].selected);
            }
        }
    }

    #[test]
    fn collapsed_work_shows_only_the_agent_final_message() {
        let mut state = visual_preview::fixture("session-activity");
        state.session_work_expanded.clear();
        let mut runtime = Runtime::new(state, view, (1040.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("session-work-header-1").is_some());
        assert!(runtime.find("session-message-1").is_some());
        for key in [
            "session-reasoning-1-0",
            "session-reasoning-1-1",
            "session-commentary-1-0",
            "session-tool-tool-example",
        ] {
            assert!(runtime.find(key).is_none(), "collapsed work shows {key}");
        }

        let (x, y) = runtime.find("session-work-header-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.session_work_expanded.contains(&1));
        for key in [
            "session-reasoning-1-0",
            "session-reasoning-1-1",
            "session-commentary-1-0",
            "session-tool-tool-example",
            "session-message-1",
        ] {
            assert!(runtime.find(key).is_some(), "expanded work omits {key}");
        }
    }

    #[test]
    fn base_tool_series_labels_match_active_and_completed_calls() {
        for (name, summary, active, past, active_plural, past_plural) in [
            (
                "read",
                "Read example.txt",
                "Reading example.txt",
                "Read example.txt",
                "Reading 2 files",
                "Read 2 files",
            ),
            (
                "write",
                "Write example.txt",
                "Writing example.txt",
                "Wrote example.txt",
                "Writing 2 files",
                "Wrote 2 files",
            ),
            (
                "edit",
                "Edit example.txt",
                "Editing example.txt",
                "Edited example.txt",
                "Editing 2 files",
                "Edited 2 files",
            ),
            (
                "bash",
                "Run cargo check",
                "Running cargo check",
                "Ran cargo check",
                "Running 2 commands",
                "Ran 2 commands",
            ),
            (
                "powershell",
                "Run Get-Process",
                "Running Get-Process",
                "Ran Get-Process",
                "Running 2 commands",
                "Ran 2 commands",
            ),
        ] {
            let tool = SessionToolSummary {
                name: name.to_owned(),
                summary: summary.to_owned(),
                ..Default::default()
            };
            assert_eq!(tool_single_label(&tool, true), active);
            assert_eq!(tool_single_label(&tool, false), past);
            assert_eq!(
                combined_tool_series_label(&[&tool, &tool], true),
                active_plural
            );
            assert_eq!(
                combined_tool_series_label(&[&tool, &tool], false),
                past_plural
            );
        }
        let prefixed = SessionToolSummary {
            name: "read".to_owned(),
            summary: "Discovery: Read example.txt".to_owned(),
            ..Default::default()
        };
        assert_eq!(tool_single_label(&prefixed, true), "Reading example.txt");
        let command = SessionToolSummary {
            name: "bash".to_owned(),
            summary: "Run whoami".to_owned(),
            ..Default::default()
        };
        let edit = SessionToolSummary {
            name: "edit".to_owned(),
            summary: "Edit example.txt".to_owned(),
            ..Default::default()
        };
        assert_eq!(tool_single_label(&command, false), "Ran whoami");
        assert_eq!(
            combined_tool_series_label(&[&command, &edit, &edit], false),
            "Ran a command, edited 2 files"
        );
        assert_eq!(
            combined_tool_series_label(&[&edit, &command, &edit], false),
            "Edited 2 files, ran a command"
        );
    }

    #[test]
    fn webfetch_series_labels_distinguish_queries_and_pages() {
        let query = SessionToolSummary {
            name: "web_search".to_owned(),
            summary: "Web search example research".to_owned(),
            ..Default::default()
        };
        let page = SessionToolSummary {
            name: "web_fetch".to_owned(),
            summary: "Web view https://example.test/a".to_owned(),
            ..Default::default()
        };
        let edit = SessionToolSummary {
            name: "edit".to_owned(),
            summary: "Edit example.txt".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            tool_single_label(&query, true),
            "Web searching \"example research\""
        );
        assert_eq!(
            tool_single_label(&query, false),
            "Web searched \"example research\""
        );
        assert_eq!(
            tool_single_label(&page, true),
            "Web viewing https://example.test/a"
        );
        assert_eq!(
            tool_single_label(&page, false),
            "Web viewed https://example.test/a"
        );
        assert_eq!(
            combined_tool_series_label(&[&query, &query], true),
            "Web searching 2 queries"
        );
        assert_eq!(
            combined_tool_series_label(&[&query, &query], false),
            "Web searched 2 queries"
        );
        assert_eq!(
            combined_tool_series_label(&[&page, &page], true),
            "Web viewing 2 pages"
        );
        assert_eq!(
            combined_tool_series_label(&[&page, &page], false),
            "Web viewed 2 pages"
        );
        assert_eq!(
            combined_tool_series_label(&[&query, &page, &edit], false),
            "Web searched a query, web viewed a page, edited a file"
        );
        let old_page = SessionToolSummary {
            summary: "Web https://example.test/old".to_owned(),
            ..page.clone()
        };
        assert_eq!(
            tool_single_label(&old_page, false),
            "Web viewed https://example.test/old"
        );
    }

    #[test]
    fn surface_series_labels_use_queries_and_surface_names() {
        let edit = SessionToolSummary {
            name: "edit".to_owned(),
            summary: "Edit example.txt".to_owned(),
            ..Default::default()
        };
        for (name, summary, active, past, active_plural, past_plural, joined) in [
            (
                "surface_query",
                "Surface query: parser",
                "Searching surfaces for \"parser\"",
                "Searched surfaces for \"parser\"",
                "Searching surfaces for 2 queries",
                "Searched surfaces for 2 queries",
                "Searched surfaces, edited a file",
            ),
            (
                "surface_read",
                "Surface name: Example repository",
                "Inspecting surface of Example repository",
                "Inspected surface of Example repository",
                "Inspecting 2 surfaces",
                "Inspected 2 surfaces",
                "Inspected a surface, edited a file",
            ),
            (
                "surface_save",
                "Surface name: Example repository",
                "Persisting surface of Example repository",
                "Persisted surface of Example repository",
                "Persisting 2 surfaces",
                "Persisted 2 surfaces",
                "Persisted a surface, edited a file",
            ),
            (
                "surface_threat_model_edit",
                "Surface name: Example repository",
                "Modeling surface of Example repository",
                "Modeled surface of Example repository",
                "Modeling 2 surfaces",
                "Modeled 2 surfaces",
                "Modeled a surface, edited a file",
            ),
        ] {
            let tool = SessionToolSummary {
                name: name.to_owned(),
                summary: summary.to_owned(),
                ..Default::default()
            };
            assert_eq!(tool_single_label(&tool, true), active);
            assert_eq!(tool_single_label(&tool, false), past);
            assert_eq!(
                combined_tool_series_label(&[&tool, &tool], true),
                active_plural
            );
            assert_eq!(
                combined_tool_series_label(&[&tool, &tool], false),
                past_plural
            );
            assert_eq!(combined_tool_series_label(&[&tool, &edit], false), joined);
        }
        let prefixed = SessionToolSummary {
            name: "surface_read".to_owned(),
            summary: "Discovery: Surface name: Example repository".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            tool_single_label(&prefixed, false),
            "Inspected surface of Example repository"
        );
        let old = SessionToolSummary {
            summary: "read surface".to_owned(),
            ..prefixed
        };
        assert_eq!(tool_single_label(&old, false), "Inspected a surface");
    }

    #[test]
    fn findings_series_labels_use_queries_and_titles() {
        let edit = SessionToolSummary {
            name: "edit".to_owned(),
            summary: "Edit example.txt".to_owned(),
            ..Default::default()
        };
        for (name, summary, active, past, active_plural, past_plural, joined) in [
            (
                "findings_query",
                "Finding query: parser",
                "Searching findings for \"parser\"",
                "Searched findings for \"parser\"",
                "Searching findings for 2 queries",
                "Searched findings for 2 queries",
                "Searched findings, edited a file",
            ),
            (
                "findings_read",
                "Finding title: Example finding",
                "Inspecting finding of Example finding",
                "Inspected finding of Example finding",
                "Inspecting 2 findings",
                "Inspected 2 findings",
                "Inspected a finding, edited a file",
            ),
            (
                "findings_create",
                "Finding title: Example finding",
                "Creating finding of Example finding",
                "Created finding of Example finding",
                "Creating 2 findings",
                "Created 2 findings",
                "Created a finding, edited a file",
            ),
            (
                "findings_update",
                "Finding title: Example finding",
                "Updating finding of Example finding",
                "Updated finding of Example finding",
                "Updating 2 findings",
                "Updated 2 findings",
                "Updated a finding, edited a file",
            ),
            (
                "findings_complete_state",
                "Finding title: Example finding",
                "Transitioning finding of Example finding",
                "Transitioned finding of Example finding",
                "Transitioning 2 findings",
                "Transitioned 2 findings",
                "Transitioned a finding, edited a file",
            ),
            (
                "findings_reject",
                "Finding title: Example finding",
                "Rejecting finding of Example finding",
                "Rejected finding of Example finding",
                "Rejecting 2 findings",
                "Rejected 2 findings",
                "Rejected a finding, edited a file",
            ),
        ] {
            let tool = SessionToolSummary {
                name: name.to_owned(),
                summary: summary.to_owned(),
                ..Default::default()
            };
            assert_eq!(tool_single_label(&tool, true), active);
            assert_eq!(tool_single_label(&tool, false), past);
            assert_eq!(
                combined_tool_series_label(&[&tool, &tool], true),
                active_plural
            );
            assert_eq!(
                combined_tool_series_label(&[&tool, &tool], false),
                past_plural
            );
            assert_eq!(combined_tool_series_label(&[&tool, &edit], false), joined);
        }
        let prefixed = SessionToolSummary {
            name: "findings_read".to_owned(),
            summary: "Discovery: Finding title: Example finding".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            tool_single_label(&prefixed, false),
            "Inspected finding of Example finding"
        );
        let old = SessionToolSummary {
            summary: "read finding".to_owned(),
            ..prefixed
        };
        assert_eq!(tool_single_label(&old, false), "Inspected a finding");
    }

    #[test]
    fn agent_feedback_and_goal_status_series_labels() {
        let feedback = SessionToolSummary {
            name: "agent_feedback".to_owned(),
            summary: "Record agent feedback".to_owned(),
            ..Default::default()
        };
        assert!(series_tool(&feedback));
        assert_eq!(
            tool_single_label(&feedback, true),
            "Providing agent feedback"
        );
        assert_eq!(
            tool_single_label(&feedback, false),
            "Provided agent feedback"
        );
        assert_eq!(
            combined_tool_series_label(&[&feedback, &feedback], true),
            "Providing agent feedback"
        );
        assert_eq!(
            combined_tool_series_label(&[&feedback, &feedback], false),
            "Provided agent feedback"
        );

        let status = SessionToolSummary {
            name: "goal_status".to_owned(),
            summary: "Goal status: achieved".to_owned(),
            ..Default::default()
        };
        assert!(series_tool(&status));
        assert_eq!(
            tool_single_label(&status, true),
            "Marking goal status as achieved"
        );
        assert_eq!(
            tool_single_label(&status, false),
            "Marked goal status as achieved"
        );
        assert_eq!(
            combined_tool_series_label(&[&status, &status], true),
            "Marking goal status 2 times"
        );
        assert_eq!(
            combined_tool_series_label(&[&status, &status], false),
            "Marked goal status 2 times"
        );
        assert_eq!(
            combined_tool_series_label(&[&feedback, &status], false),
            "Provided agent feedback, marked goal status as achieved"
        );
        let prefixed = SessionToolSummary {
            summary: "Discovery: Goal status: waiting_on_external_state".to_owned(),
            ..status
        };
        assert_eq!(
            tool_single_label(&prefixed, false),
            "Marked goal status as waiting_on_external_state"
        );
        let old = SessionToolSummary {
            summary: "Record Goal Mode status".to_owned(),
            ..prefixed
        };
        assert_eq!(tool_single_label(&old, false), "Marked goal status");
    }

    #[test]
    fn swarm_tools_have_specific_single_and_grouped_labels() {
        let delegate = SessionToolSummary {
            name: "swarm_delegate".to_owned(),
            summary: "Run tool".to_owned(),
            ..Default::default()
        };
        assert!(series_tool(&delegate));
        assert_eq!(tool_single_label(&delegate, true), "Delegating agent");
        assert_eq!(tool_single_label(&delegate, false), "Delegated agent");
        assert_eq!(
            combined_tool_series_label(&[&delegate, &delegate], false),
            "Delegated agent (2 calls)"
        );
        let status = SessionToolSummary {
            name: "swarm_status".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            combined_tool_series_label(&[&delegate, &status], false),
            "Delegated agent, checked Swarm status"
        );
    }

    #[test]
    fn numeric_limits_keep_only_positive_bounded_digits() {
        let mut edit = TextEdit::new("0");
        normalize_positive_limit(&mut edit, 120);
        assert!(edit.text.is_empty());

        let mut edit = TextEdit::new("a0012b");
        edit.set_selection(2, 6);
        normalize_positive_limit(&mut edit, 120);
        assert_eq!(edit.text, "12");
        assert_eq!((edit.anchor, edit.focus), (0, 2));

        let mut edit = TextEdit::new("1209");
        normalize_positive_limit(&mut edit, 120);
        assert_eq!(edit.text, "120");
    }

    #[test]
    fn custom_models_keep_provider_identity_in_composer() {
        let provider = |id: &str, name: &str| CustomProvider {
            id: id.to_owned(),
            name: name.to_owned(),
            base_url: "https://api.example.test/v1".to_owned(),
            models: vec![ModelEntry {
                id: "shared-model".to_owned(),
                display_name: "Shared Model".to_owned(),
            }],
            lead_model: "shared-model".to_owned(),
            small_model: "shared-model".to_owned(),
            reasoning: false,
            api_key_configured: true,
        };
        let state = State {
            custom_providers: vec![
                provider("custom-first", "First API"),
                provider("custom-second", "Second API"),
            ],
            lead_provider: Some(Provider::Custom),
            lead_custom_provider_id: "custom-second".to_owned(),
            ..State::default()
        };
        assert_eq!(
            selected_model(&state).unwrap().id,
            "custom-second::shared-model"
        );
        assert_eq!(choices(&state).len(), 2);
        let labels: Vec<_> = options(&state, MenuSection::Provider)
            .into_iter()
            .map(|option| option.label)
            .collect();
        assert_eq!(labels, ["First API", "Second API"]);
        assert_eq!(options(&state, MenuSection::Model).len(), 1);
    }

    #[test]
    fn unconfigured_custom_provider_has_no_model_choices() {
        let mut state = State {
            custom_providers: vec![CustomProvider {
                id: "custom-example".to_owned(),
                name: "Example API".to_owned(),
                base_url: "https://api.example.test/v1".to_owned(),
                models: vec![ModelEntry {
                    id: "example-model".to_owned(),
                    display_name: "Example Model".to_owned(),
                }],
                lead_model: "example-model".to_owned(),
                small_model: "example-model".to_owned(),
                reasoning: false,
                api_key_configured: false,
            }],
            ..State::default()
        };
        assert!(!has_configured_provider(&state));
        assert!(choices(&state).is_empty());
        state.custom_providers[0].api_key_configured = true;
        assert!(has_configured_provider(&state));
        assert_eq!(choices(&state).len(), 1);
    }

    #[test]
    fn configured_openai_remains_in_provider_menu_after_catalog_failure() {
        let mut state = State {
            auth_loaded: true,
            lead_provider: Some(Provider::OpenAi),
            ..State::default()
        };
        state.auth_status[Provider::OpenAi.index()] = AuthStatus {
            subscription: true,
            ..AuthStatus::default()
        };
        state.model_errors[crate::catalog_index(
            Provider::OpenAi,
            beale_contracts::v1::AuthMethod::Subscription,
        )] = "Model catalog unavailable".to_owned();
        assert!(choices(&state).is_empty());
        let providers = options(&state, MenuSection::Provider);
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].label, "OpenAI · Retry models");
        super::toggle_menu(&mut state);
        assert!(state.composer_menu_open);
        assert_eq!(
            state.composer_menu_navigation.section,
            MenuSection::Provider
        );

        state.composer_menu_open = false;
        state.auth_status[Provider::Xai.index()].subscription = true;
        state.model_catalogs
            [crate::catalog_index(Provider::Xai, beale_contracts::v1::AuthMethod::Subscription)] =
            Some(crate::provider_models::ModelCatalog {
                models: vec![crate::provider_models::ModelEntry {
                    id: "example-model".to_owned(),
                    name: "Example Model".to_owned(),
                }],
                lead: "example-model".to_owned(),
                small: "example-model".to_owned(),
            });
        assert!(selected_model(&state).is_none());
        assert_eq!(options(&state, MenuSection::Provider).len(), 2);
        super::toggle_menu(&mut state);
        assert_eq!(
            state.composer_menu_navigation.section,
            MenuSection::Provider
        );
    }

    #[test]
    fn saved_model_never_silently_falls_back_to_the_catalog_default() {
        use super::ModelSelection;
        use beale_contracts::v1::AuthMethod;
        let mut state = State {
            lead_provider: Some(Provider::OpenAi),
            ..State::default()
        };
        state.auth_status[Provider::OpenAi.index()].subscription = true;
        state.new_research_model = Some(ModelSelection {
            provider: Provider::OpenAi,
            method: AuthMethod::Subscription,
            id: "example-model-alpha".into(),
        });
        let index = crate::catalog_index(Provider::OpenAi, AuthMethod::Subscription);
        state.model_catalogs[index] = Some(crate::provider_models::ModelCatalog {
            models: vec![crate::provider_models::ModelEntry {
                id: "example-model-beta".into(),
                name: "Example Model Beta".into(),
            }],
            lead: "example-model-beta".into(),
            small: "example-model-beta".into(),
        });
        assert!(selected_model(&state).is_none());
        state.model_catalogs[index].as_mut().unwrap().models.push(
            crate::provider_models::ModelEntry {
                id: "example-model-alpha".into(),
                name: "Example Model Alpha".into(),
            },
        );
        assert_eq!(selected_model(&state).unwrap().id, "example-model-alpha");
    }

    #[test]
    fn work_duration_uses_hours_minutes_and_seconds() {
        assert_eq!(work_duration(0), "0s");
        assert_eq!(work_duration(999), "0s");
        assert_eq!(work_duration(28_999), "28s");
        assert_eq!(work_duration(60_000), "1m");
        assert_eq!(work_duration(62_000), "1m 2s");
        assert_eq!(work_duration(3_600_000), "1h");
        assert_eq!(work_duration(3_661_999), "1h 1m 1s");
    }

    #[test]
    fn transcript_links_only_open_web_destinations() {
        assert!(is_web_link("https://example.test/research"));
        assert!(is_web_link("http://example.test"));
        assert!(!is_web_link("file:///example.txt"));
        assert!(!is_web_link("javascript:alert(1)"));
        assert!(!is_web_link("https://"));
    }
    #[test]
    fn oai948_has_one_phase_and_reuses_swarm_compute_controls() {
        let mut state = swarm_fixture(true, true);
        select_swarm_configuration(&mut state, "oai_948");
        assert_eq!(state.new_research_swarm, SwarmConfiguration::Oai948);
        assert!(super::subagents_selected(&state));
        assert_eq!(
            ComputePurpose::visible(&state),
            &[
                ComputePurpose::Lead,
                ComputePurpose::Discovery,
                ComputePurpose::Validation
            ]
        );
        let mut runtime = Runtime::new(state, view, (1040.0, 900.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-phase-control").is_some());
        runtime.update(|state, _| select_swarm_configuration(state, "subagents"));
        runtime.frame(0.0);
        assert!(runtime.find("new-research-phase-control").is_none());
    }
}
