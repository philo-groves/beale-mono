//! Desktop controls consume host snapshots; they never open runtime storage.
use crate::{AUTH_HANDLE, State, ThemeStyle, design::FadeText, fleet_connection, ui_font};
use beale_contracts::{
    pacing::{self, AccountBinding, AccountingReply, AccountingRequest, AccountingSnapshot},
    swarm_allocation::{
        self, Allocation, AllocationPhase, DeletionStep, DiscardPreview, HostAllocationReply,
        HostAllocationRequest, RetainedEnvironment, RetentionAction,
    },
    swarm_container::{self, ConfigurationReadiness, ImageConfiguration, LinuxArchitecture},
    swarm_ui::ScanOverview,
    v1::{FleetContainerEngine, FleetCpuArchitecture, SwarmDestination, SwarmPacingTarget},
};
use rune::{El, TextEdit, col, el, icon, row, text, text_input};
use serde::{Serialize, de::DeserializeOwned};

#[derive(Clone)]
pub(crate) struct DestinationChoice {
    pub host_name: String,
    pub readiness: ConfigurationReadiness,
    pub engine: FleetContainerEngine,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComputeHost {
    id: String,
    name: String,
    architecture: LinuxArchitecture,
    engine: FleetContainerEngine,
}

impl ComputeHost {
    fn architecture_label(&self) -> &'static str {
        match self.architecture {
            LinuxArchitecture::Amd64 => "AMD64",
            LinuxArchitecture::Arm64 => "Arm64",
        }
    }
}

fn compute_host(server: &fleet_connection::FleetServer) -> Option<ComputeHost> {
    if !server.enabled || server.condition != "Online" {
        return None;
    }
    let architecture = match FleetCpuArchitecture::try_from(server.cpu_architecture).ok()? {
        FleetCpuArchitecture::Amd64 => LinuxArchitecture::Amd64,
        FleetCpuArchitecture::Arm64 => LinuxArchitecture::Arm64,
        FleetCpuArchitecture::Unknown => return None,
    };
    let engine = FleetContainerEngine::try_from(server.container_engine).ok()?;
    if engine == FleetContainerEngine::Unknown {
        return None;
    }
    Some(ComputeHost {
        id: server.id.clone(),
        name: if server.display_name.is_empty() {
            server.host_name.clone()
        } else {
            server.display_name.clone()
        },
        architecture,
        engine,
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComputeKind {
    Discovery,
    Validation,
}
impl ComputeKind {
    fn destination(self, controls: &Controls) -> &Option<SwarmDestination> {
        match self {
            Self::Discovery => &controls.discovery_destination,
            Self::Validation => &controls.validation_destination,
        }
    }
    fn destination_mut(self, controls: &mut Controls) -> &mut Option<SwarmDestination> {
        match self {
            Self::Discovery => &mut controls.discovery_destination,
            Self::Validation => &mut controls.validation_destination,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Discovery => "discovery",
            Self::Validation => "validation",
        }
    }
    fn allows(self, usage: swarm_container::ComputeUsage) -> bool {
        match self {
            Self::Discovery => usage.discovery,
            Self::Validation => usage.validation,
        }
    }
}
#[derive(Clone)]
pub(crate) struct HostInventory {
    pub connection: String,
    pub name: String,
    pub allocations: Vec<Allocation>,
    pub environments: Vec<RetainedEnvironment>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct AccountContext {
    host: String,
    model: crate::new_research::ModelSelection,
}
fn account_context(state: &State) -> Option<AccountContext> {
    Some(AccountContext {
        host: state.swarm_controls.account_host.clone(),
        model: crate::new_research::selected_model(state)?,
    })
}
fn resolved_account(state: &State) -> Result<&AccountBinding, String> {
    let c = &state.swarm_controls;
    if c.account_context.is_none() || c.account_context != account_context(state) {
        return Err("Resolve the current host and provider account first.".into());
    }
    c.account
        .as_ref()
        .and_then(|a| a.binding.as_ref())
        .ok_or_else(|| "Resolve the provider account first.".into())
}
fn apply_account_resolution(
    state: &mut State,
    epoch: u64,
    context: AccountContext,
    result: Result<AccountingSnapshot, String>,
) {
    if state.swarm_controls.account_epoch != epoch {
        return;
    }
    state.swarm_controls.busy = false;
    if account_context(state).as_ref() != Some(&context) {
        return;
    }
    match result {
        Ok(snapshot) => {
            if let Some(b) = &snapshot.binding {
                state.swarm_controls.group = TextEdit::new(&b.group_id);
                state.swarm_controls.owner = TextEdit::new(&b.owner_host_id);
                state.swarm_controls.participants = TextEdit::new(b.participants.join(", "));
            }
            state.swarm_controls.account = Some(snapshot);
            state.swarm_controls.account_context = Some(context);
            state.swarm_controls.error.clear();
        }
        Err(error) => state.swarm_controls.error = error,
    }
}
pub(crate) struct Controls {
    pub discovery_destination: Option<SwarmDestination>,
    pub validation_destination: Option<SwarmDestination>,
    pub pacing: Vec<SwarmPacingTarget>,
    pub choices: Vec<DestinationChoice>,
    pub inventories: Vec<HostInventory>,
    pub hosts: Vec<(String, String)>,
    pub compute_hosts: Vec<ComputeHost>,
    pub selector_open: Option<ComputeKind>,
    pub image: TextEdit,
    pub container_hosts: Vec<String>,
    container_default_pending: bool,
    pub container_host_menu_open: bool,
    container_host_menu_cursor: usize,
    container_draft_id: String,
    pub(crate) container_edit_locked: bool,
    container_save_pending: bool,
    pub loading: bool,
    refresh_pending: bool,
    inventory_epoch: u64,
    inventory_mutating: bool,
    pub busy: bool,
    pub error: String,
    refresh_error: String,
    account_context: Option<AccountContext>,
    account_epoch: u64,
    pub notice: String,
    pub account_open: bool,
    pub account_host: String,
    pub account: Option<AccountingSnapshot>,
    pub group: TextEdit,
    pub owner: TextEdit,
    pub participants: TextEdit,
    pub pace_amount: TextEdit,
    pub pace_interval: TextEdit,
    pub denomination: TextEdit,
    pub pace_kind: usize,
    pub discard: Option<(String, DiscardPreview)>,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            discovery_destination: None,
            validation_destination: None,
            pacing: vec![],
            choices: vec![],
            inventories: vec![],
            hosts: vec![("local".into(), "Local app server".into())],
            compute_hosts: vec![],
            selector_open: None,
            image: TextEdit::new(""),
            container_hosts: vec!["local".into()],
            container_default_pending: false,
            container_host_menu_open: false,
            container_host_menu_cursor: 0,
            container_draft_id: uuid::Uuid::new_v4().to_string(),
            container_edit_locked: false,
            container_save_pending: false,
            loading: false,
            refresh_pending: false,
            inventory_epoch: 0,
            inventory_mutating: false,
            busy: false,
            error: String::new(),
            refresh_error: String::new(),
            account_context: None,
            account_epoch: 0,
            notice: String::new(),
            account_open: false,
            account_host: "local".into(),
            account: None,
            group: TextEdit::new(""),
            owner: TextEdit::new(""),
            participants: TextEdit::new(""),
            pace_amount: TextEdit::new(""),
            pace_interval: TextEdit::new("60"),
            denomination: TextEdit::new("USD"),
            pace_kind: 0,
            discard: None,
        }
    }
}

pub(crate) async fn request<T: DeserializeOwned>(
    host: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<T, String> {
    request_on(
        &fleet_connection::host_connection(host).await?,
        path,
        body.as_ref(),
    )
    .await
}
/// A request on a connection already probed for this refresh pass.
async fn request_on<T: DeserializeOwned>(
    connection: &fleet_connection::HostConnection,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<T, String> {
    let response = connection
        .request(path, body)
        .send()
        .await
        .map_err(|_| "App-server connection unavailable.".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "The host rejected this operation ({}). Refresh its current state before retrying.",
            response.status().as_u16()
        ));
    }
    serde_json::from_slice(
        &fleet_connection::read_limited(response, fleet_connection::CONTROL_REPLY_LIMIT).await?,
    )
    .map_err(|_| "Unsupported app-server response; rebuild participating hosts together.".into())
}
fn body(value: &impl Serialize) -> Result<serde_json::Value, String> {
    serde_json::to_value(value).map_err(|_| "Could not encode host request.".into())
}

struct InventorySnapshot {
    hosts: Vec<(String, String)>,
    compute_hosts: Vec<ComputeHost>,
    choices: Vec<DestinationChoice>,
    inventories: Vec<HostInventory>,
    error: String,
}
/// Hosts whose inventory is fetched at the same time during one pass.
const INVENTORY_CONCURRENCY: usize = 4;

/// Runs `fetch` for every reachable host with at most `limit` hosts in flight,
/// keeping host order. Unreachable hosts keep their connection error.
async fn for_each_host<C, T, F, Fut>(
    targets: Vec<(String, String, Result<C, String>)>,
    limit: usize,
    fetch: F,
) -> Vec<(String, String, Result<T, String>)>
where
    F: Fn(C) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    use futures_util::StreamExt;
    futures_util::stream::iter(targets.into_iter().map(|(id, name, connection)| {
        let pending = connection.map(&fetch);
        async move {
            let result = match pending {
                Ok(pending) => pending.await,
                Err(error) => Err(error),
            };
            (id, name, result)
        }
    }))
    .buffered(limit.max(1))
    .collect()
    .await
}

async fn fetch_inventory() -> Result<InventorySnapshot, String> {
    // One Tailscale status read and descriptor probe per host for the whole
    // pass; both inventory requests reuse that connection.
    let fleet_connection::ConnectedFleet {
        snapshot: fleet,
        mut connections,
    } = fleet_connection::connect().await?;
    let compute_hosts: Vec<ComputeHost> = std::iter::once(&fleet.local)
        .chain(fleet.servers.iter())
        .filter_map(compute_host)
        .collect();
    let mut hosts = vec![("local".to_owned(), "Local app server".to_owned())];
    hosts.extend(fleet.servers.into_iter().filter(|s| s.enabled).map(|s| {
        (
            s.id,
            if s.display_name.is_empty() {
                s.host_name
            } else {
                s.display_name
            },
        )
    }));
    let mut choices = Vec::new();
    let mut inventories = Vec::new();
    let mut errors = Vec::new();
    let inventory_request = body(&HostAllocationRequest::Inventory)?;
    let targets = hosts
        .iter()
        .map(|(id, name)| {
            let connection = connections
                .iter()
                .position(|(candidate, _)| candidate == id)
                .map(|index| connections.swap_remove(index).1)
                .unwrap_or_else(|| Err("App server is unavailable.".to_owned()));
            (id.clone(), name.clone(), connection)
        })
        .collect();
    let results = for_each_host(targets, INVENTORY_CONCURRENCY, |connection| {
        let inventory_request = &inventory_request;
        async move {
            let (configurations, allocations) = futures_util::join!(
                request_on::<Vec<ConfigurationReadiness>>(
                    &connection,
                    swarm_container::CONFIGURATIONS_PATH,
                    None,
                ),
                request_on::<HostAllocationReply>(
                    &connection,
                    swarm_allocation::PATH,
                    Some(inventory_request),
                ),
            );
            Ok((configurations, allocations))
        }
    })
    .await;
    for (connection, name, result) in results {
        let (configurations, allocations) = match result {
            Ok(replies) => replies,
            Err(e) => {
                errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        match configurations {
            Ok(configs) => {
                let engine = compute_hosts
                    .iter()
                    .find(|host| host.id == connection)
                    .map_or(FleetContainerEngine::Unknown, |host| host.engine);
                choices.extend(configs.into_iter().map(|readiness| DestinationChoice {
                    host_name: name.clone(),
                    readiness,
                    engine,
                }));
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
        match allocations {
            Ok(HostAllocationReply::Inventory {
                allocations,
                environments,
            }) => inventories.push(HostInventory {
                connection,
                name,
                allocations,
                environments,
            }),
            Ok(_) => errors.push(format!("{name}: unsupported allocation inventory")),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    Ok(InventorySnapshot {
        hosts,
        compute_hosts,
        choices,
        inventories,
        error: errors.join("\n"),
    })
}
fn apply_inventory(state: &mut State, epoch: u64, result: Result<InventorySnapshot, String>) {
    if epoch != state.swarm_controls.inventory_epoch {
        return;
    }
    match result {
        Ok(snapshot) => {
            state.swarm_controls.hosts = snapshot.hosts;
            state.swarm_controls.compute_hosts = snapshot.compute_hosts;
            if state.fleet.add_resource_dialog_open
                && state.swarm_controls.container_default_pending
            {
                let engine = if state.fleet.resource_type
                    == crate::fleet_view::ComputeResourceType::Podman
                {
                    FleetContainerEngine::Podman
                } else {
                    FleetContainerEngine::Docker
                };
                if let Some(host) = state
                    .swarm_controls
                    .compute_hosts
                    .iter()
                    .find(|host| host.engine == engine)
                {
                    state.swarm_controls.container_hosts = vec![host.id.clone()];
                    state.swarm_controls.container_default_pending = false;
                }
            }
            state.swarm_controls.choices = snapshot.choices;
            state.swarm_controls.inventories = snapshot.inventories;
            state.swarm_controls.refresh_error = snapshot.error;
        }
        Err(error) => state.swarm_controls.refresh_error = error,
    }
}
/// User-triggered refresh: a request that lands during a load or mutation is
/// queued and runs once that work completes.
pub(crate) fn refresh(state: &mut State) {
    if state.swarm_controls.loading || state.swarm_controls.inventory_mutating {
        state.swarm_controls.refresh_pending = true;
        return;
    }
    start_inventory_load(state);
}

/// Periodic or navigation refresh: skipped while a load or mutation is in
/// flight (both deliver fresh inventory), so a slow pass is never re-run
/// back to back.
pub(crate) fn poll(state: &mut State) {
    if state.swarm_controls.loading || state.swarm_controls.inventory_mutating {
        return;
    }
    start_inventory_load(state);
}

fn start_inventory_load(state: &mut State) {
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.swarm_controls.loading = true;
    state.swarm_controls.inventory_epoch = state.swarm_controls.inventory_epoch.wrapping_add(1);
    let epoch = state.swarm_controls.inventory_epoch;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not start Hive connection.".to_owned())
            .and_then(|rt| rt.block_on(fetch_inventory()));
        handle.update(move |state, _| {
            state.swarm_controls.loading = false;
            apply_inventory(state, epoch, result);
            if std::mem::take(&mut state.swarm_controls.refresh_pending) {
                refresh(state);
            }
        });
    });
}

/// A mode change is an explicit user action. Feature refresh never calls this.
pub(crate) fn select_mode(state: &mut State, mode: String) {
    if mode.is_empty()
        && (state.swarm_controls.discovery_destination.is_some()
            || state.swarm_controls.validation_destination.is_some()
            || !state.swarm_controls.pacing.is_empty())
    {
        state.swarm_controls.discovery_destination = None;
        state.swarm_controls.validation_destination = None;
        state.swarm_controls.selector_open = None;
        state.swarm_controls.pacing.clear();
        state.swarm_controls.notice =
            "Destinations and pacing cleared. This new session will run locally with No Subagents."
                .into();
    }
    state.new_research_swarm_id = mode;
}
pub(crate) fn validate_draft(
    mode: &str,
    enabled: bool,
    discovery_destination: Option<&SwarmDestination>,
    validation_destination: Option<&SwarmDestination>,
    pacing: &[SwarmPacingTarget],
) -> Result<(), String> {
    if mode.is_empty()
        && (discovery_destination.is_some()
            || validation_destination.is_some()
            || !pacing.is_empty())
    {
        return Err("No Subagents cannot have destinations or Swarm pacing. Clear these selections before Start.".into());
    }
    if !mode.is_empty() && !enabled {
        return Err("Swarms is disabled for new sessions. Enable it or intentionally choose No Subagents to run locally.".into());
    }
    if [discovery_destination, validation_destination]
        .into_iter()
        .flatten()
        .any(|d| {
            !beale_contracts::swarms::valid_id(&d.host_id)
                || !beale_contracts::swarms::valid_id(&d.configuration_id)
        })
    {
        return Err("Invalid saved destination. Correct the draft before Start.".into());
    }
    if pacing.len() > 64 {
        return Err("Too many saved pacing targets.".into());
    }
    let mut groups = std::collections::HashSet::new();
    for p in pacing {
        if !groups.insert(&p.budget_group_id)
            || !beale_contracts::swarms::valid_id(&p.budget_group_id)
            || !(1..=604800).contains(&p.interval_seconds)
            || p.amount == 0
            || p.amount > 1_000_000_000_000
            || !match p.unit.as_str() {
                "subscription" => {
                    p.amount <= 10000 && beale_contracts::swarms::valid_id(&p.denomination)
                }
                "currency" => {
                    p.denomination.len() == 3
                        && p.denomination.bytes().all(|b| b.is_ascii_uppercase())
                }
                "credits" => p.denomination.is_empty(),
                _ => false,
            }
        {
            return Err("Invalid saved pacing target. Correct the amount, unit, account, and interval before Start.".into());
        }
    }
    Ok(())
}
fn label(value: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    text(value.into())
        .font(ui_font(13.0, 400.0))
        .color(theme.color("#bdbdbd"))
        .wrap()
}
fn button(key: impl Into<String>, title: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    let title = title.into();
    el().key(key.into())
        .role("button")
        .focusable(true)
        .label(title.clone())
        .min_h(32.0)
        .min_w(0.0)
        .px(10.0)
        .py(6.0)
        .center()
        .radius(8.0)
        .fill(theme.color("#292929"))
        .hover(theme.color("#414141"))
        .child(
            text(title)
                .min_w(0.0)
                .wrap()
                .font(ui_font(13.0, 500.0))
                .color(theme.color("#eeeeee")),
        )
}
fn input(
    key: &'static str,
    title: &'static str,
    edit: &TextEdit,
    accessor: fn(&mut State) -> &mut TextEdit,
    theme: ThemeStyle<'_>,
) -> El {
    col().w_full().gap(5.0).child(label(title, theme)).child(
        text_input(edit, ui_font(14.0, 400.0))
            .key(key)
            .label(title)
            .single_line()
            .w_full()
            .h(34.0)
            .padding(8.0)
            .radius(8.0)
            .fill(theme.color("#242424"))
            .color(theme.color("#eeeeee"))
            .on_edit(accessor),
    )
}
fn compute_row(state: &State, kind: ComputeKind, enabled: bool, theme: ThemeStyle<'_>) -> El {
    let controls = &state.swarm_controls;
    let selected = kind.destination(controls);
    let title = match kind {
        ComputeKind::Discovery => "Discovery Compute",
        ComputeKind::Validation => "Validation Compute",
    };
    let key = kind.key();
    let selection = selected.as_ref().map_or_else(
        || "Locally".to_owned(),
        |destination| {
            controls
                .choices
                .iter()
                .find(|choice| {
                    kind.allows(choice.readiness.configuration.used_for)
                        && choice.readiness.host_id == destination.host_id
                        && choice.readiness.configuration.id == destination.configuration_id
                })
                .map_or_else(
                    || format!("Unavailable: {}", destination.configuration_id),
                    |choice| {
                        format!(
                            "{} — {}",
                            choice.readiness.configuration.image, choice.host_name
                        )
                    },
                )
        },
    );
    let mut selector = button(format!("scan-{key}-compute"), selection, theme);
    if enabled {
        selector = selector.on_press(move |state: &mut State| {
            state.swarm_controls.selector_open =
                (state.swarm_controls.selector_open != Some(kind)).then_some(kind);
            if state.swarm_controls.selector_open.is_some() {
                refresh(state);
            }
        });
    } else {
        selector = selector.focusable(false).opacity(0.5);
    }
    let mut section = col()
        .w_full()
        .child(crate::workspace_creation::row_with_control(
            title,
            "Choose one VM or container configuration, or run locally.",
            selector,
            theme,
        ));
    if controls.selector_open == Some(kind) && enabled {
        let mut menu = col()
            .key(format!("scan-{key}-compute-menu"))
            .w_full()
            .gap(6.0)
            .pb(12.0)
            .child(
                button(format!("scan-{key}-locally"), "Locally", theme).on_press(
                    move |state: &mut State| {
                        *kind.destination_mut(&mut state.swarm_controls) = None;
                        state.swarm_controls.selector_open = None;
                    },
                ),
            );
        for (index, choice) in controls.choices.iter().enumerate() {
            if !kind.allows(choice.readiness.configuration.used_for) {
                continue;
            }
            let destination = SwarmDestination {
                host_id: choice.readiness.host_id.clone(),
                configuration_id: choice.readiness.configuration.id.clone(),
            };
            menu = menu.child(
                button(
                    format!("scan-{key}-destination-{index}"),
                    format!(
                        "{} — {}",
                        choice.readiness.configuration.image, choice.host_name
                    ),
                    theme,
                )
                .on_press(move |state: &mut State| {
                    *kind.destination_mut(&mut state.swarm_controls) = Some(destination.clone());
                    state.swarm_controls.selector_open = None;
                }),
            );
        }
        if controls.choices.is_empty() {
            menu = menu.child(label(
                if controls.loading {
                    "Loading configurations…"
                } else {
                    "No saved container configurations. Register an image in Hive to begin. VM execution will be supported later."
                },
                theme,
            ));
        }
        section = section.child(menu);
    }
    section
}

pub(crate) fn new_scan(state: &State, theme: ThemeStyle<'_>) -> El {
    let c = &state.swarm_controls;
    let enabled =
        crate::extensions_view::swarms_enabled(state) && !state.new_research_swarm_id.is_empty();
    let compute = crate::settings_form_card(
        [
            compute_row(state, ComputeKind::Discovery, enabled, theme),
            compute_row(state, ComputeKind::Validation, enabled, theme),
        ],
        theme,
    )
    .max_w(640.0)
    .self_center();
    let mut view = col()
        .key("scan-execution-controls")
        .w_full()
        .gap(10.0)
        .child(compute);
    if !crate::extensions_view::swarms_enabled(state) && !state.new_research_swarm_id.is_empty() {
        view = view.child(
            button("scan-local-mode", "Choose No Subagents", theme)
                .on_press(|s: &mut State| select_mode(s, String::new())),
        );
    }
    if enabled {
        view = view.child(
            button("scan-account-pacing", "Account & pacing", theme).on_press(|s: &mut State| {
                s.swarm_controls.account_open = !s.swarm_controls.account_open;
                refresh(s);
            }),
        );
    }
    if c.account_open && enabled {
        view = view.child(account_form(state, theme));
    }
    for (i, p) in c.pacing.iter().enumerate() {
        view = view.child(
            row()
                .gap(8.0)
                .child(label(
                    format!(
                        "{}: {} {} {} / {} seconds",
                        p.budget_group_id,
                        display_amount(p),
                        if p.unit == "subscription" {
                            "percentage points"
                        } else {
                            &p.unit
                        },
                        p.denomination,
                        p.interval_seconds
                    ),
                    theme,
                ))
                .child(
                    button(format!("remove-pace-{i}"), "Remove", theme).on_press(
                        move |s: &mut State| {
                            s.swarm_controls.pacing.remove(i);
                        },
                    ),
                ),
        );
    }
    if !c.notice.is_empty() {
        view = view.child(label(&c.notice, theme));
    }
    if !c.error.is_empty() {
        view = view.child(label(&c.error, theme));
    }
    if !c.refresh_error.is_empty() {
        view = view.child(label(&c.refresh_error, theme));
    }
    if let Err(e) = validate_draft(
        &state.new_research_swarm_id,
        crate::extensions_view::swarms_enabled(state),
        c.discovery_destination.as_ref(),
        c.validation_destination.as_ref(),
        &c.pacing,
    ) {
        view = view.child(label(e, theme));
    }
    view
}

pub(crate) fn begin_container_draft(state: &mut State) {
    let c = &mut state.swarm_controls;
    c.container_draft_id = uuid::Uuid::new_v4().to_string();
    c.container_hosts = c
        .compute_hosts
        .iter()
        .find(|host| host.engine == FleetContainerEngine::Docker)
        .map(|host| vec![host.id.clone()])
        .unwrap_or_default();
    c.container_default_pending = c.container_hosts.is_empty();
    c.container_host_menu_open = false;
    c.container_edit_locked = false;
    c.container_save_pending = false;
    c.error.clear();
}
pub(crate) fn select_container_engine(state: &mut State, podman: bool) {
    let engine = if podman {
        FleetContainerEngine::Podman
    } else {
        FleetContainerEngine::Docker
    };
    let c = &mut state.swarm_controls;
    c.container_hosts = c
        .compute_hosts
        .iter()
        .find(|host| host.engine == engine)
        .map(|host| vec![host.id.clone()])
        .unwrap_or_default();
    c.container_default_pending = c.container_hosts.is_empty();
    c.container_host_menu_open = false;
    c.error.clear();
}

fn container_registration_plan(
    c: &Controls,
    engine: FleetContainerEngine,
    used_for: swarm_container::ComputeUsage,
    allow_auto_scaling: bool,
) -> Result<Vec<(ComputeHost, ImageConfiguration)>, String> {
    if c.container_hosts.is_empty() {
        return Err("Choose at least one app server.".into());
    }
    let mut plan = Vec::with_capacity(c.container_hosts.len());
    for host_id in &c.container_hosts {
        let host = c
            .compute_hosts
            .iter()
            .find(|host| host.id == *host_id && host.engine == engine)
            .ok_or_else(|| {
                "A selected app server is unavailable or has an unsupported CPU architecture."
                    .to_owned()
            })?;
        let config = ImageConfiguration {
            version: 1,
            id: c.container_draft_id.clone(),
            revision: 1,
            image: c.image.text.trim().to_owned(),
            architecture: host.architecture,
            used_for,
            allow_auto_scaling,
            options: Default::default(),
        };
        config.validate().map_err(str::to_owned)?;
        plan.push((host.clone(), config));
    }
    Ok(plan)
}

async fn register_container_plan<F, Fut>(
    plan: Vec<(ComputeHost, ImageConfiguration)>,
    register: F,
) -> Result<String, String>
where
    F: Fn(String, ImageConfiguration) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let results = futures_util::future::join_all(plan.into_iter().map(|(host, config)| {
        let operation = register(host.id, config);
        async move { (host.name, operation.await) }
    }))
    .await;
    let mut succeeded = 0;
    let mut failed = Vec::new();
    for (name, result) in results {
        match result {
            Ok(()) => succeeded += 1,
            Err(error) => failed.push(format!("{name}: {error}")),
        }
    }
    if failed.is_empty() {
        Ok(format!(
            "Compute resource saved on {succeeded} app server(s). Instances are allocated as research requires."
        ))
    } else {
        Err(format!(
            "Saved on {succeeded} app server(s); {} failed. Retry with the same resource or cancel. {}",
            failed.len(),
            failed.join("; ")
        ))
    }
}

pub(crate) fn save_docker_container(state: &mut State) {
    save_container(state, FleetContainerEngine::Docker);
}
pub(crate) fn save_podman_container(state: &mut State) {
    save_container(state, FleetContainerEngine::Podman);
}
fn save_container(state: &mut State, engine: FleetContainerEngine) {
    if state.swarm_controls.busy {
        return;
    }
    let plan = match container_registration_plan(
        &state.swarm_controls,
        engine,
        state.fleet.resource_usage,
        state.fleet.allow_auto_scaling,
    ) {
        Ok(plan) => plan,
        Err(error) => {
            state.swarm_controls.error = error;
            return;
        }
    };
    state.swarm_controls.error.clear();
    let path = if engine == FleetContainerEngine::Podman {
        swarm_container::PODMAN_CONFIGURATIONS_PATH
    } else {
        swarm_container::CONFIGURATIONS_PATH
    };
    run(state, move || async move {
        register_container_plan(plan, |host_id, config| async move {
            let readiness: ConfigurationReadiness =
                request(&host_id, path, Some(body(&config)?)).await?;
            if readiness.configuration != config {
                return Err("App server returned a different image configuration.".to_owned());
            }
            Ok(())
        })
        .await
    });
    if state.swarm_controls.busy {
        state.swarm_controls.container_save_pending = true;
        state.swarm_controls.container_edit_locked = true;
        state.swarm_controls.container_host_menu_open = false;
        state.fleet.resource_type_open = false;
        state.fleet.usage_menu_open = false;
    } else {
        state.swarm_controls.error = "Desktop is not ready.".into();
    }
}
pub(crate) fn container_fields(state: &State, podman: bool, theme: ThemeStyle<'_>) -> Vec<El> {
    let c = &state.swarm_controls;
    let engine = if podman {
        FleetContainerEngine::Podman
    } else {
        FleetContainerEngine::Docker
    };
    let compatible_hosts: Vec<_> = c
        .compute_hosts
        .iter()
        .filter(|host| host.engine == engine)
        .collect();
    let host_label = match c.container_hosts.as_slice() {
        [] => "Choose app servers".to_owned(),
        [id] => c
            .compute_hosts
            .iter()
            .find(|host| host.id == *id && host.engine == engine)
            .map_or_else(
                || "Selected server unavailable".to_owned(),
                |host| host.name.clone(),
            ),
        selected => format!("{} app servers selected", selected.len()),
    };
    let host_width = (rune::text::measure(&host_label, &[], ui_font(14.0, 400.0), None).0 + 48.0)
        .ceil()
        .clamp(100.0, 260.0);
    let mut hosts = row()
        .key("container-host-select")
        .role("button")
        .label(format!("Runs On: {host_label}"))
        .w(host_width)
        .h(32.0)
        .px(10.0)
        .center_y()
        .gap(8.0)
        .radius(8.0)
        .continuous_corners()
        .fill(theme.color("#282828"))
        .border(1.0, theme.color("#383838"))
        .hover(theme.color("#414141"))
        .child(
            text(host_label)
                .grow(1.0)
                .fade_truncate()
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#e2e2e2")),
        )
        .child(
            icon(
                if c.container_host_menu_open {
                    &crate::icons::CHEVRON_UP
                } else {
                    &crate::icons::CHEVRON_DOWN
                },
                13.0,
            )
            .color(theme.color("#b8b8b8")),
        );
    if !c.container_edit_locked && !compatible_hosts.is_empty() {
        hosts = hosts.on_press(|state: &mut State| {
            state.fleet.resource_type_open = false;
            state.fleet.usage_menu_open = false;
            state.swarm_controls.container_host_menu_open =
                !state.swarm_controls.container_host_menu_open;
        });
    } else {
        hosts = hosts.focusable(false).opacity(0.5);
    }
    vec![
        crate::workspace_creation::row_with_control(
            "Runs On",
            if compatible_hosts.is_empty() {
                "No compatible app servers are connected."
            } else {
                "Select each app server that will offer this image."
            },
            hosts,
            theme,
        ),
        crate::workspace_creation::row_with_control(
            "Image",
            if podman {
                "Podman image name and tag."
            } else {
                "Docker image name and tag."
            },
            crate::workspace_creation::field(
                &c.image,
                "container-image",
                "Image name and tag",
                theme,
                |s| &mut s.swarm_controls.image,
            )
            .w(220.0)
            .focusable(!c.container_edit_locked)
            .opacity(if c.container_edit_locked { 0.5 } else { 1.0 }),
            theme,
        ),
    ]
}

pub(crate) fn container_host_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    let c = &state.swarm_controls;
    let engine = if state.fleet.resource_type == crate::fleet_view::ComputeResourceType::Podman {
        FleetContainerEngine::Podman
    } else {
        FleetContainerEngine::Docker
    };
    let hosts: Vec<_> = c
        .compute_hosts
        .iter()
        .filter(|host| host.engine == engine)
        .collect();
    let menu_width = hosts
        .iter()
        .map(|host| rune::text::measure(&host.name, &[], ui_font(14.0, 400.0), None).0)
        .fold(0.0_f32, f32::max);
    crate::in_place_menu::panel(
        "container-host-select".to_owned(),
        crate::in_place_menu::MenuSpec {
            title: "Runs On",
            width: (menu_width + 52.0).ceil().clamp(160.0, 300.0),
            item_help: None,
        },
        c.container_host_menu_cursor
            .min(hosts.len().saturating_sub(1)),
        hosts
            .iter()
            .map(|host| crate::in_place_menu::MenuItem {
                value: host.id.clone(),
                label: host.name.clone(),
                detail: Some(host.architecture_label().to_owned()),
                selected: c.container_hosts.contains(&host.id),
            })
            .collect(),
        theme,
        (
            |state: &mut State, index| state.swarm_controls.container_host_menu_cursor = index,
            |state: &mut State, value, _tx| {
                let c = &mut state.swarm_controls;
                let selected_engine = if state.fleet.resource_type
                    == crate::fleet_view::ComputeResourceType::Podman
                {
                    FleetContainerEngine::Podman
                } else {
                    FleetContainerEngine::Docker
                };
                if !c
                    .compute_hosts
                    .iter()
                    .any(|host| host.id == value && host.engine == selected_engine)
                    || c.container_edit_locked
                {
                    return;
                }
                if let Some(index) = c.container_hosts.iter().position(|id| *id == value) {
                    c.container_hosts.remove(index);
                } else {
                    c.container_hosts.push(value);
                }
                c.container_default_pending = false;
            },
        ),
    )
    .modal(true, |state: &mut State| {
        state.swarm_controls.container_host_menu_open = false;
    })
}
/// Reload even after a rejected action or a lost acknowledgement. The original
/// action result is retained independently of inventory/transport health.
async fn mutate_and_reload<T>(
    operation: impl std::future::Future<Output = Result<String, String>>,
    reload: impl FnOnce() -> T,
) -> (Result<String, String>, Result<InventorySnapshot, String>)
where
    T: std::future::Future<Output = Result<InventorySnapshot, String>>,
{
    let result = operation.await;
    (result, reload().await)
}
fn finish_mutation(
    state: &mut State,
    epoch: u64,
    result: Result<String, String>,
    inventory: Result<InventorySnapshot, String>,
) {
    state.swarm_controls.busy = false;
    state.swarm_controls.inventory_mutating = false;
    state.swarm_controls.notice.clear();
    let saved_container = std::mem::take(&mut state.swarm_controls.container_save_pending);
    let succeeded = result.is_ok();
    match result {
        Ok(message) => {
            state.swarm_controls.error.clear();
            state.swarm_controls.notice = message;
        }
        Err(error) => state.swarm_controls.error = error,
    }
    apply_inventory(state, epoch, inventory);
    if saved_container && succeeded {
        state.fleet.add_resource_dialog_open = false;
        state.swarm_controls.container_edit_locked = false;
    }
    if std::mem::take(&mut state.swarm_controls.refresh_pending) {
        refresh(state);
    }
}
fn run<F, Fut>(state: &mut State, operation: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    if state.swarm_controls.busy {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.swarm_controls.busy = true;
    state.swarm_controls.inventory_mutating = true;
    state.swarm_controls.inventory_epoch = state.swarm_controls.inventory_epoch.wrapping_add(1);
    let epoch = state.swarm_controls.inventory_epoch;
    std::thread::spawn(move || {
        let (result, inventory) = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt.block_on(mutate_and_reload(operation(), fetch_inventory)),
            Err(_) => (
                Err("Could not start host connection.".into()),
                Err("Current environment state unavailable.".into()),
            ),
        };
        handle.update(move |s, _| finish_mutation(s, epoch, result, inventory));
    });
}

fn resolve_account(state: &mut State) {
    let Some(context) = account_context(state) else {
        state.swarm_controls.error = "Choose a provider/model first.".into();
        return;
    };
    let host = context.host.clone();
    let Some(model) = crate::new_research::selected_model(state) else {
        state.swarm_controls.error = "Choose a provider/model first.".into();
        return;
    };
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    if state.swarm_controls.busy {
        return;
    }
    state.swarm_controls.busy = true;
    state.swarm_controls.account_epoch = state.swarm_controls.account_epoch.wrapping_add(1);
    let epoch = state.swarm_controls.account_epoch;
    state.swarm_controls.account = None;
    state.swarm_controls.account_context = None;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not start account connection.".to_owned())
            .and_then(|rt| {
                rt.block_on(async {
                    let reply: AccountingReply = request(
                        &host,
                        pacing::PATH,
                        Some(body(&AccountingRequest::Resolve {
                            provider: model.provider.id() as i32,
                            subscription: model.method
                                == beale_contracts::v1::AuthMethod::Subscription,
                            model: model.id,
                        })?),
                    )
                    .await?;
                    let AccountingReply::Binding(binding) = reply else {
                        return Err("Invalid account binding.".into());
                    };
                    let reply: AccountingReply = request(
                        &host,
                        pacing::PATH,
                        Some(body(&AccountingRequest::Status {
                            group_id: binding.group_id,
                        })?),
                    )
                    .await?;
                    match reply {
                        AccountingReply::Status(s) => Ok(*s),
                        _ => Err("Invalid account status.".into()),
                    }
                })
            });
        handle.update(move |s, _| apply_account_resolution(s, epoch, context, result));
    });
}
fn account_form(state: &State, theme: ThemeStyle<'_>) -> El {
    let c = &state.swarm_controls;
    let mut view=col().key("account-pacing-form").w_full().gap(8.0)
        .child(label("Provider/account pacing is best effort, not a spending cap. Resolve the selected model's account before setting a target.",theme))
        .child(button("account-resolve","Resolve / refresh account",theme).on_press(resolve_account));
    if let Some(snapshot) = &c.account
        && let Ok(b) = resolved_account(state)
    {
        view = view.child(label(
            format!(
                "Provider {} · account group {} · authority {} · generation {} · {} · {:?}",
                b.provider_id,
                b.group_id,
                b.owner_host_id,
                b.generation,
                if b.limited_identity {
                    "Limited local identity"
                } else {
                    "Explicit / stable identity"
                },
                snapshot.coordination_mode
            ),
            theme,
        ));
    }
    view = view.child(
        row()
            .gaps(6.0, 6.0)
            .children(c.hosts.iter().map(|(id, name)| {
                let id = id.clone();
                button(
                    format!("account-host-{id}"),
                    format!(
                        "{}{}",
                        if c.account_host == id {
                            "Selected: "
                        } else {
                            ""
                        },
                        name
                    ),
                    theme,
                )
                .on_press(move |s: &mut State| {
                    s.swarm_controls.account_host = id.clone();
                    s.swarm_controls.account = None;
                })
            })),
    );
    view=view.child(input("account-group","Opaque account-budget group",&c.group,|s|&mut s.swarm_controls.group,theme))
        .child(input("account-owner","Accounting authority host ID",&c.owner,|s|&mut s.swarm_controls.owner,theme))
        .child(input("account-participants","Participating leader host IDs (comma separated)",&c.participants,|s|&mut s.swarm_controls.participants,theme))
        .child(label("Use a new opaque group to replace automatic grouping, and the same group and authority on each participating host. Changing an established authority requires drained handover; it cannot be overwritten here.",theme))
        .child(button("account-save","Save explicit grouping",theme).on_press(save_binding))
        .child(button("pace-kind",["API currency","Provider credits","Subscription allowance"][c.pace_kind],theme).on_press(|s:&mut State|{s.swarm_controls.pace_kind=(s.swarm_controls.pace_kind+1)%3;s.swarm_controls.denomination=TextEdit::new(match s.swarm_controls.pace_kind{0=>"USD",1=>"",_=>"primary"});}))
        .child(input("pace-amount",if c.pace_kind==2{"Percentage points per interval"}else{"Currency / credit units per interval"},&c.pace_amount,|s|&mut s.swarm_controls.pace_amount,theme))
        .child(input("pace-denomination",if c.pace_kind==2{"Named allowance window"}else{"Currency code (empty for credits)"},&c.denomination,|s|&mut s.swarm_controls.denomination,theme))
        .child(input("pace-interval","Interval in seconds",&c.pace_interval,|s|&mut s.swarm_controls.pace_interval,theme))
        .child(button("pace-add","Set account target",theme).on_press(add_pacing));
    view
}
fn save_binding(state: &mut State) {
    let host = state.swarm_controls.account_host.clone();
    let Some(model) = crate::new_research::selected_model(state) else {
        return;
    };
    let c = &state.swarm_controls;
    let old = match resolved_account(state) {
        Ok(b) => b,
        Err(e) => {
            state.swarm_controls.error = e;
            return;
        }
    };
    let b = AccountBinding {
        group_id: c.group.text.trim().into(),
        provider_id: old.provider_id.clone(),
        owner_host_id: c.owner.text.trim().into(),
        generation: old.generation,
        participants: c
            .participants
            .text
            .split(',')
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        limited_identity: false,
    };
    let custom = if model.provider == crate::Provider::Custom {
        model.id.split_once("::").map_or("", |(id, _)| id)
    } else {
        ""
    };
    let route = format!(
        "provider-{}:{}:{custom}",
        model.provider.id() as i32,
        if model.method == beale_contracts::v1::AuthMethod::Subscription {
            "subscription"
        } else {
            "api"
        }
    );
    run(state, move || async move {
        fleet_connection::sync_account_authority(&host, &b.owner_host_id).await?;
        let reply: AccountingReply = request(
            &host,
            pacing::PATH,
            Some(body(&AccountingRequest::Bind { route, binding: b })?),
        )
        .await?;
        if !matches!(reply, AccountingReply::Saved) {
            return Err("The host did not accept the account grouping.".into());
        }
        Ok(
            "Account grouping saved. Resolve / refresh account to inspect its current state."
                .into(),
        )
    });
}
fn display_amount(target: &SwarmPacingTarget) -> String {
    let (scale, digits) = if target.unit == "subscription" {
        (100, 2)
    } else {
        (1_000_000, 6)
    };
    let amount = format!(
        "{}.{:0width$}",
        target.amount / scale,
        target.amount % scale,
        width = digits
    );
    amount
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
fn decimal_units(value: &str, scale: u64) -> Option<u64> {
    let (whole, fraction) = value.trim().split_once('.').unwrap_or((value.trim(), ""));
    let digits = scale.ilog10() as usize;
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > digits
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let fraction = if fraction.is_empty() {
        0
    } else {
        fraction
            .parse::<u64>()
            .ok()?
            .checked_mul(10u64.pow((digits - fraction.len()) as u32))?
    };
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(scale)?
        .checked_add(fraction)
}
fn add_pacing(state: &mut State) {
    let binding = match resolved_account(state) {
        Ok(b) => b,
        Err(e) => {
            state.swarm_controls.error = e;
            return;
        }
    };
    if state.swarm_controls.group.text.trim() != binding.group_id {
        state.swarm_controls.error =
            "Save and resolve this account group before setting its target.".into();
        return;
    }
    let c = &state.swarm_controls;
    let Some(amount) = decimal_units(
        &c.pace_amount.text,
        if c.pace_kind == 2 { 100 } else { 1_000_000 },
    ) else {
        state.swarm_controls.error =
            "Enter a positive amount with at most two subscription or six currency decimal places."
                .into();
        return;
    };
    let target = SwarmPacingTarget {
        budget_group_id: c.group.text.trim().into(),
        interval_seconds: c.pace_interval.text.parse().unwrap_or(0),
        unit: ["currency", "credits", "subscription"][c.pace_kind].into(),
        denomination: c.denomination.text.trim().into(),
        amount,
    };
    if let Err(e) = validate_draft(
        &state.new_research_swarm_id,
        crate::extensions_view::swarms_enabled(state),
        c.discovery_destination.as_ref(),
        c.validation_destination.as_ref(),
        std::slice::from_ref(&target),
    ) {
        state.swarm_controls.error = e;
        return;
    }
    state
        .swarm_controls
        .pacing
        .retain(|p| p.budget_group_id != target.budget_group_id);
    state.swarm_controls.pacing.push(target);
    state.swarm_controls.error.clear();
}

/// `ending` is whether an End scan request for this scan is in flight.
pub(crate) fn session(
    detail: &beale_contracts::v1::SessionDetail,
    ending: bool,
    theme: ThemeStyle<'_>,
) -> El {
    let mut view = col().key("session-swarm-overview").w_full().gap(6.0);
    for warning in &detail.pacing_warnings {
        view = view.child(label(warning, theme));
    }
    if detail.swarm_id.is_empty() {
        return view;
    }
    let overview = crate::swarm_overview(detail);
    // Decided apart from the full overview: a scan from a newer host can
    // still be ended when its status cannot be displayed.
    if overview.running {
        view = view.child(if ending {
            label("Ending session…", theme)
        } else {
            button("session-end-swarm-scan", "End session", theme).on_press(crate::end_swarm_scan)
        });
    }
    let Some(snapshot) = overview.snapshot.as_ref() else {
        return view.child(label("Swarm status unavailable. Refresh from a compatible app server; this session retains its saved execution configuration.",theme));
    };
    view=view.child(label(format!("{} · definition revision {} · {}",snapshot.definition_id,snapshot.definition_revision,if snapshot.destinations.is_empty(){"Local execution".into()}else{format!("{} saved destinations",snapshot.destinations.len())}),theme))
        .child(label(format!("Leader-only review: {}\nGlobal toggles apply to new sessions and cannot disable this saved rule. Edit a new definition revision for future sessions. Use End session to stop this hierarchy.",snapshot.leader_rule),theme));
    for agent in &snapshot.agents {
        let uncertain = agent.termination_unconfirmed || agent.unknown_commands > 0;
        let saved_state =
            if uncertain && agent.summary.state == beale_contracts::swarms::AgentState::Completed {
                "Completion awaiting reconciliation".to_owned()
            } else {
                format!("{:?}", agent.summary.state)
            };
        let status = if agent.termination_unconfirmed {
            "Termination unconfirmed".into()
        } else if agent.unknown_commands > 0 {
            format!("{} command outcomes unknown", agent.unknown_commands)
        } else if agent.summary.state == beale_contracts::swarms::AgentState::Queued {
            "Queued assignment — instance not started".into()
        } else {
            "Execution state confirmed".into()
        };
        if agent.unknown_commands > 0 && agent.termination_unconfirmed {
            view = view.child(label(
                format!(
                    "{} command outcomes unknown; reconcile before repeating effects.",
                    agent.unknown_commands
                ),
                theme,
            ));
        }
        view = view.child(label(
            format!(
                "{:?} {} ({}) · parent {} · {saved_state} · {status} · {} pending · {} queued wakes{}",
                agent.summary.role,
                if agent.summary.name.is_empty() { agent.summary.id.as_str() } else { agent.summary.name.as_str() },
                agent.summary.profile.id,
                agent
                    .summary
                    .parent_id
                    .as_deref()
                    .and_then(|id| snapshot.agents.iter().find(|a| a.summary.id == id))
                    .map_or("none", |a| if a.summary.name.is_empty() { a.summary.id.as_str() } else { a.summary.name.as_str() }),
                agent.pending_assignments,
                agent.queued_wakes,
                if agent.resumable && !agent.termination_unconfirmed && agent.unknown_commands == 0
                {
                    " · resumable with relevant context"
                } else {
                    ""
                }
            ),
            theme,
        ));
    }
    view
}

fn grouped_configurations(choices: &[DestinationChoice]) -> Vec<Vec<&DestinationChoice>> {
    let mut groups: std::collections::BTreeMap<(&str, &str), Vec<&DestinationChoice>> =
        std::collections::BTreeMap::new();
    for choice in choices {
        groups
            .entry((
                choice.readiness.configuration.id.as_str(),
                choice.readiness.configuration.image.as_str(),
            ))
            .or_default()
            .push(choice);
    }
    groups.into_values().collect()
}

pub(crate) fn fleet(state: &State, theme: ThemeStyle<'_>) -> Vec<El> {
    let c = &state.swarm_controls;
    let mut views = Vec::new();
    if !c.error.is_empty() {
        views.push(label(&c.error, theme));
    }
    if !c.refresh_error.is_empty() {
        views.push(label(&c.refresh_error, theme));
    }
    if !c.notice.is_empty() {
        views.push(label(&c.notice, theme));
    }
    if state.fleet.tab == crate::fleet_view::FleetTab::Available {
        return views;
    }
    for (i, group) in grouped_configurations(&c.choices).into_iter().enumerate() {
        let image = &group[0].readiness.configuration.image;
        let engine = match group[0].engine {
            FleetContainerEngine::Docker => "Docker",
            FleetContainerEngine::Podman => "Podman",
            FleetContainerEngine::Unknown => "Container",
        };
        views.push(
            col()
                .key(format!("fleet-container-config-{i}"))
                .w_full()
                .gap(5.0)
                .child(
                    row()
                        .gap(8.0)
                        .child(icon(&crate::icons::PACKAGE, 18.0).color(theme.color("#eeeeee")))
                        .child(label(
                            format!(
                                "{engine} configuration · {image} · {} app server(s) · Auto-Scaling {}",
                                group.len(),
                                if group[0].readiness.configuration.allow_auto_scaling { "On" } else { "Off" }
                            ),
                            theme,
                        )),
                )
                .children(group.into_iter().map(|choice| {
                    label(
                        format!(
                            "{} · {} · {:?}{}",
                            choice.host_name,
                            choice
                                .readiness
                                .configuration
                                .architecture
                                .docker_platform(),
                            choice.readiness.state,
                            choice
                                .readiness
                                .reason
                                .as_ref()
                                .map_or(String::new(), |reason| format!(": {reason}"))
                        ),
                        theme,
                    )
                })),
        );
    }
    for inventory in &c.inventories {
        // Canceled rows are history; listing them buries live work.
        for a in inventory.allocations.iter().filter(|a| {
            a.phase != AllocationPhase::Canceled
                && (state.fleet.tab != crate::fleet_view::FleetTab::Enabled
                    || matches!(a.request.domain.as_str(), "docker" | "podman"))
        }) {
            views.push(label(
                format!(
                    "{} instance {} · {} · {:?} · reserved storage {} MiB{}",
                    if a.request.domain == "native" {
                        "Native local (no OS isolation)"
                    } else {
                        "Container"
                    },
                    a.request.instance,
                    inventory.name,
                    a.phase,
                    a.request.storage.iter().map(|s| s.bytes).sum::<u64>() / (1024 * 1024),
                    a.reason
                        .as_ref()
                        .map_or(String::new(), |r| format!(" · {r}"))
                ),
                theme,
            ));
        }
        for e in &inventory.environments {
            let native = inventory
                .allocations
                .iter()
                .any(|a| a.request.instance == e.instance && a.request.domain == "native");
            if native && state.fleet.tab == crate::fleet_view::FleetTab::Enabled {
                continue;
            }
            let deleting = e.deletion != DeletionStep::Retained;
            let mut card=col().key(format!("environment-{}",e.instance)).w_full().gap(6.0).child(label(format!("{} environment {} · {} · {} · deadline {} · {} protected references · {} pending outputs",if native{"Native local (no OS isolation)"}else{"Retained container"},e.instance,inventory.name,if e.deletion==DeletionStep::Deleted{"Deleted"}else if deleting{"Deletion in progress"}else if e.keep{"Keep"}else{"Retained"},e.deadline_ms.map_or("while session is active".into(),|ms|chrono::DateTime::from_timestamp_millis(ms).map_or("unknown".into(),|d|d.to_rfc3339())),e.references.len(),e.pending_outputs.len()),theme));
            if !deleting {
                let (host, instance, generation, keep) = (
                    inventory.connection.clone(),
                    e.instance.clone(),
                    e.generation,
                    !e.keep,
                );
                card = card.child(
                    button(
                        format!("environment-keep-{}", e.instance),
                        if keep { "Keep" } else { "Release Keep" },
                        theme,
                    )
                    .on_press(move |s: &mut State| {
                        retention(
                            s,
                            host.clone(),
                            instance.clone(),
                            generation,
                            RetentionAction::Keep { value: keep },
                        )
                    }),
                );
                let blocked = e.keep
                    || !e.references.is_empty()
                    || !e.termination_confirmed
                    || !e.checkpoint_confirmed
                    || !e.pending_outputs.is_empty();
                if blocked {
                    card = card.child(label(
                        format!(
                            "Delete now blocked: {}{}{}{}{}",
                            if e.keep { "Keep enabled. " } else { "" },
                            if !e.references.is_empty() {
                                "Active/protected references. "
                            } else {
                                ""
                            },
                            if !e.termination_confirmed {
                                "Termination unconfirmed. "
                            } else {
                                ""
                            },
                            if !e.checkpoint_confirmed {
                                "Checkpoint unconfirmed. "
                            } else {
                                ""
                            },
                            if !e.pending_outputs.is_empty() {
                                "Unpublished pending outputs. "
                            } else {
                                ""
                            }
                        ),
                        theme,
                    ));
                } else {
                    let (host, instance, generation) = (
                        inventory.connection.clone(),
                        e.instance.clone(),
                        e.generation,
                    );
                    card = card.child(
                        button(
                            format!("environment-delete-{}", e.instance),
                            "Delete now",
                            theme,
                        )
                        .on_press(move |s: &mut State| {
                            retention(
                                s,
                                host.clone(),
                                instance.clone(),
                                generation,
                                RetentionAction::ClaimDelete { now: true },
                            )
                        }),
                    );
                }
                if !e.pending_outputs.is_empty() {
                    let (host, instance, generation) = (
                        inventory.connection.clone(),
                        e.instance.clone(),
                        e.generation,
                    );
                    card = card.child(
                        button(
                            format!("environment-discard-{}", e.instance),
                            "Review pending-output discard",
                            theme,
                        )
                        .on_press(move |s: &mut State| {
                            preview_discard(s, host.clone(), instance.clone(), generation)
                        }),
                    );
                }
            }
            views.push(card);
        }
    }
    if let Some((host, preview)) = &c.discard {
        let (host, preview) = (host.clone(), preview.clone());
        views.push(col().key("discard-preview").gap(8.0).child(label(format!("Discard these unpublished operations from {}: {}. Published evidence remains intact. This cannot be undone.",preview.instance,preview.operations.iter().cloned().collect::<Vec<_>>().join(", ")),theme)).child(button("discard-confirm","Discard listed pending outputs",theme).on_press(move |s:&mut State|{let(host,preview)=(host.clone(),preview.clone());run(s,move ||async move{let reply:HostAllocationReply=request(&host,swarm_allocation::PATH,Some(body(&HostAllocationRequest::ConfirmDiscard{preview})?)).await?;allocation_result(reply)});s.swarm_controls.discard=None;})).child(button("discard-cancel","Cancel",theme).on_press(|s:&mut State|s.swarm_controls.discard=None)));
    }
    views
}
fn allocation_result(reply: HostAllocationReply) -> Result<String, String> {
    match reply{HostAllocationReply::Rejected{reason}=>Err(reason),HostAllocationReply::Busy{}=>Err("The host is busy; refresh and retry.".into()),_=>Ok("Environment updated. Refresh shows whether Keep/resume or cleanup won; deletion never removes published evidence.".into())}
}
fn retention(
    state: &mut State,
    host: String,
    instance: String,
    generation: u64,
    action: RetentionAction,
) {
    run(state, move || async move {
        let reply: HostAllocationReply = request(
            &host,
            swarm_allocation::PATH,
            Some(body(&HostAllocationRequest::Retention {
                instance,
                generation,
                action,
            })?),
        )
        .await?;
        allocation_result(reply)
    });
}
fn preview_discard(state: &mut State, host: String, instance: String, generation: u64) {
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    if state.swarm_controls.busy {
        return;
    }
    state.swarm_controls.busy = true;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not start host connection.".to_owned())
            .and_then(|rt| {
                rt.block_on(async {
                    request::<HostAllocationReply>(
                        &host,
                        swarm_allocation::PATH,
                        Some(body(&HostAllocationRequest::PreviewDiscard {
                            instance,
                            generation,
                        })?),
                    )
                    .await
                })
            });
        handle.update(move |s, _| {
            s.swarm_controls.busy = false;
            match result {
                Ok(HostAllocationReply::DiscardPreview { preview }) => {
                    s.swarm_controls.discard = Some((host, preview))
                }
                Ok(reply) => {
                    if let Err(e) = allocation_result(reply) {
                        s.swarm_controls.error = e;
                    }
                }
                Err(e) => s.swarm_controls.error = e,
            }
        });
    });
}

/// Synthetic offline snapshots only; never resolves hosts or starts inference.
pub(crate) fn preview(state: &mut State, variant: &str) {
    if !variant.starts_with("stage9-") {
        return;
    }
    let c = &mut state.swarm_controls;
    c.compute_hosts = vec![ComputeHost {
        id: "local".into(),
        name: "Example Linux host".into(),
        architecture: LinuxArchitecture::Amd64,
        engine: FleetContainerEngine::Docker,
    }];
    c.choices=vec![DestinationChoice{host_name:"Example Linux host".into(),readiness:ConfigurationReadiness{configuration:ImageConfiguration{version:1,id:"image-example".into(),revision:1,image:"example/research-environment-with-a-long-image-name:synthetic-review-build".into(),architecture:LinuxArchitecture::Amd64,used_for:Default::default(),allow_auto_scaling:true,options:Default::default()},host_id:"host-example".into(),state:swarm_container::Readiness::Unavailable,reason:Some("Preparation failed: shell unavailable. Choose a compatible image or retry preparation.".into()),image_digest:None},engine:FleetContainerEngine::Docker}];
    c.selector_open = (variant == "stage9-destinations").then_some(ComputeKind::Discovery);
    state.fleet.add_resource_dialog_open = variant == "stage9-container-form";
    c.account_open = variant == "stage9-pacing";
    c.image = TextEdit::new("ubuntu:24.04");
    c.group = TextEdit::new("account-example");
    c.owner = TextEdit::new("host-example");
    c.participants = TextEdit::new("host-example, second-host-example");
    c.pace_amount = TextEdit::new("1.25");
    if variant == "stage9-local" {
        state.new_research_swarm_id.clear();
        c.notice = "Destinations cleared. This session will run locally with No Subagents.".into();
        c.choices.clear();
    }
    if variant == "stage9-empty" {
        c.choices.clear();
        state.fleet = Default::default();
    }
    if variant == "stage9-retention" {
        c.inventories.push(HostInventory {
            connection: "local".into(),
            name: "Example host".into(),
            allocations: vec![],
            environments: vec![RetainedEnvironment {
                instance: "instance-example".into(),
                leader: "leader-example".into(),
                scan: "scan-example".into(),
                agent: "agent-example".into(),
                generation: 1,
                ended_at_ms: Some(1000),
                deadline_ms: Some(604801000),
                keep: true,
                references: ["published-reference-example".into()].into_iter().collect(),
                pending_outputs: ["pending-operation-example".into()].into_iter().collect(),
                termination_confirmed: false,
                checkpoint_confirmed: true,
                deletion: DeletionStep::Retained,
            }],
        });
    }
    if variant == "stage9-status"
        && let Some(detail) = &mut state.active_session
    {
        use beale_contracts::swarms::*;
        detail.swarm_id = "basic".into();
        detail.swarm_template_json = beale_swarms::template_snapshot("basic").unwrap();
        detail.pacing_warnings = vec![
            "Accounting authority unavailable. Local pacing is degraded and remains best effort."
                .into(),
        ];
        let overview=ScanOverview{ended_at_ms:None,revision:2,definition_id:"basic".into(),definition_revision:1,leader_rule:"Coordinate work and review handoffs. Delegate dedicated research to deputies and workers.".into(),destinations:vec![Destination{host_id:"host-example".into(),configuration_id:"image-example".into()}],pacing:vec![],agents:vec![beale_contracts::swarm_ui::AgentOverview{summary:AgentSummary{id:"deputy-example".into(),name:String::new(),parent_id:Some("leader-example".into()),profile:ProfileRef{id:"research_deputy".into(),revision:1},role:Role::Deputy,state:AgentState::Suspended,revision:2},pending_assignments:1,queued_wakes:1,termination_unconfirmed:true,unknown_commands:1,resumable:true}]};
        detail.swarm_overview_json = serde_json::to_string(&overview).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    fn destination() -> SwarmDestination {
        SwarmDestination {
            host_id: "host-example".into(),
            configuration_id: "image-example".into(),
        }
    }
    fn state() -> State {
        let mut s = crate::visual_preview::fixture("research");
        s.swarm_controls.choices = vec![DestinationChoice {
            host_name: "Example host".into(),
            engine: FleetContainerEngine::Docker,
            readiness: ConfigurationReadiness {
                configuration: ImageConfiguration {
                    version: 1,
                    id: "image-example".into(),
                    revision: 1,
                    image: "example/research:latest".into(),
                    architecture: LinuxArchitecture::Amd64,
                    used_for: Default::default(),
                    allow_auto_scaling: true,
                    options: Default::default(),
                },
                host_id: "host-example".into(),
                state: swarm_container::Readiness::Unprepared,
                reason: None,
                image_digest: None,
            },
        }];
        s
    }
    #[test]
    fn drafts_reject_invalid_saved_modes_and_feature_disable_without_conversion() {
        let mut s = state();
        s.swarm_controls.discovery_destination = Some(destination());
        assert!(
            validate_draft(
                "basic",
                true,
                s.swarm_controls.discovery_destination.as_ref(),
                None,
                &[]
            )
            .is_ok()
        );
        assert!(
            validate_draft(
                "basic",
                false,
                s.swarm_controls.discovery_destination.as_ref(),
                None,
                &[]
            )
            .unwrap_err()
            .contains("disabled")
        );
        assert!(
            validate_draft(
                "",
                true,
                s.swarm_controls.discovery_destination.as_ref(),
                None,
                &[]
            )
            .is_err()
        );
        s.swarm_controls.validation_destination = Some(destination());
        select_mode(&mut s, String::new());
        assert!(s.swarm_controls.discovery_destination.is_none());
        assert!(s.swarm_controls.validation_destination.is_none());
        assert!(s.swarm_controls.notice.contains("locally"));
        select_mode(&mut s, "basic".into());
        assert!(validate_draft("", false, None, None, &[]).is_ok());
        let invalid = SwarmDestination {
            host_id: "".into(),
            configuration_id: "image-example".into(),
        };
        assert!(validate_draft("basic", true, None, Some(&invalid), &[]).is_err());
    }
    #[test]
    fn single_discovery_destination_and_both_pacing_modes_roundtrip_submission() {
        use prost::Message;
        let mut s = state();
        s.swarm_controls.discovery_destination = Some(destination());
        s.swarm_controls.validation_destination = Some(SwarmDestination {
            host_id: "second-host".into(),
            configuration_id: "second-image".into(),
        });
        resolve_fixture(&mut s, "account-api");
        s.swarm_controls.pace_amount = TextEdit::new("1.25");
        add_pacing(&mut s);
        resolve_fixture(&mut s, "account-subscription");
        s.swarm_controls.pace_kind = 2;
        s.swarm_controls.pace_amount = TextEdit::new("2.75");
        s.swarm_controls.denomination = TextEdit::new("primary");
        add_pacing(&mut s);
        assert_eq!(s.swarm_controls.pacing.len(), 2);
        assert_eq!(s.swarm_controls.pacing[0].amount, 1_250_000);
        assert_eq!(s.swarm_controls.pacing[1].amount, 275);
        let request = beale_contracts::v1::SubmitSessionTurnRequest {
            swarm_id: s.new_research_swarm_id,
            swarm_destinations: s.swarm_controls.discovery_destination.into_iter().collect(),
            swarm_pacing: s.swarm_controls.pacing,
            ..Default::default()
        };
        let decoded = beale_contracts::v1::SubmitSessionTurnRequest::decode(
            request.encode_to_vec().as_slice(),
        )
        .unwrap();
        assert_eq!(decoded, request);
        assert_eq!(decoded.swarm_destinations, vec![destination()]);
        for value in ["-1", "NaN", "1.001", "1e2", "0.0001"] {
            assert!(decimal_units(value, 100).is_none());
        }
    }
    #[test]
    fn compute_selectors_are_single_choice_and_independent() {
        let mut s = state();
        s.swarm_controls.choices[0]
            .readiness
            .configuration
            .used_for
            .validation = false;
        let mut validation_choice = s.swarm_controls.choices[0].clone();
        validation_choice.host_name = "Second example host".into();
        validation_choice.readiness.host_id = "second-host".into();
        validation_choice.readiness.configuration.id = "second-image".into();
        validation_choice.readiness.configuration.image = "example/validation:latest".into();
        validation_choice.readiness.configuration.used_for = swarm_container::ComputeUsage {
            discovery: false,
            validation: true,
        };
        s.swarm_controls.choices.push(validation_choice);
        s.swarm_controls.selector_open = Some(ComputeKind::Discovery);
        let mut rt = Runtime::new(
            s,
            |s, _| new_scan(s, s.appearance.style()),
            (700.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("scan-add-container").is_none());
        assert!(rt.find("add-container-form").is_none());
        assert!(rt.find("scan-discovery-destination-1").is_none());
        let (x, y) = rt.find("scan-discovery-destination-0").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(
            rt.state.swarm_controls.discovery_destination,
            Some(destination())
        );
        let (x, y) = rt.find("scan-validation-compute").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.frame(0.2);
        assert!(rt.find("scan-validation-destination-0").is_none());
        let (x, y) = rt.find("scan-validation-destination-1").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(
            rt.state.swarm_controls.validation_destination,
            Some(SwarmDestination {
                host_id: "second-host".into(),
                configuration_id: "second-image".into(),
            })
        );
        let (x, y) = rt.find("scan-validation-compute").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.frame(0.2);
        let (x, y) = rt.find("scan-validation-locally").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.swarm_controls.validation_destination.is_none());
        assert_eq!(
            rt.state.swarm_controls.discovery_destination,
            Some(destination())
        );
        rt.update(|s, _| select_mode(s, String::new()));
        rt.frame(0.0);
        assert!(rt.find("scan-discovery-destination-0").is_none());
        let (x, y) = rt.find("scan-discovery-compute").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.swarm_controls.discovery_destination.is_none());
    }
    #[test]
    fn keyboard_opens_selector_and_selects_destination() {
        let mut rt = Runtime::new(
            state(),
            |s, _| new_scan(s, s.appearance.style()),
            (700.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        for target in ["scan-discovery-compute", "scan-discovery-destination-0"] {
            for _ in 0..12 {
                if rt
                    .elements()
                    .iter()
                    .any(|e| e.focused && e.key.as_deref() == Some(target))
                {
                    break;
                }
                rt.key(rune::KeyEvent {
                    key: rune::Key::Tab,
                    mods: Default::default(),
                });
                rt.frame(0.0);
            }
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.focused && e.key.as_deref() == Some(target)),
                "{target} must be keyboard reachable"
            );
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(" ".into()),
                mods: Default::default(),
            });
            rt.frame(0.0);
        }
        assert_eq!(
            rt.state.swarm_controls.discovery_destination,
            Some(destination())
        );
    }
    #[test]
    fn pacing_form_remains_reachable_in_minimum_window_and_formats_human_units() {
        let s = crate::visual_preview::fixture("stage9-pacing");
        let mut rt = Runtime::new(s, crate::view, (840.0, 600.0), Env::new(true, 1.0));
        rt.frame(0.0);
        for _ in 0..80 {
            if rt
                .elements()
                .iter()
                .any(|e| e.focused && e.key.as_deref() == Some("pace-add"))
            {
                break;
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: Default::default(),
            });
            rt.frame(0.0);
        }
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.focused && e.key.as_deref() == Some("pace-add"))
        );
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let (bounds, _) = rt.presented("pace-add").unwrap();
        assert!(bounds[0] >= 0.0 && bounds[0] + bounds[2] <= 840.0);
        assert!(
            bounds[1] >= 0.0 && bounds[1] + bounds[3] <= 600.0,
            "{bounds:?}"
        );
        let p = SwarmPacingTarget {
            amount: 1_250_000,
            unit: "currency".into(),
            ..Default::default()
        };
        assert_eq!(display_amount(&p), "1.25");
        assert_eq!(
            display_amount(&SwarmPacingTarget {
                amount: 275,
                unit: "subscription".into(),
                ..Default::default()
            }),
            "2.75"
        );
    }
    #[test]
    fn image_registration_has_no_instance_count_and_filters_separate_configurations() {
        let mut s = state();
        s.fleet_section = crate::fleet_view::FleetSection::VirtualMachines;
        s.fleet.add_resource_dialog_open = true;
        let mut rt = Runtime::new(
            s,
            |s, _| col().children(fleet(s, s.appearance.style())),
            (700.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("fleet-container-refresh").is_none());
        assert!(rt.find("container-image").is_none());
        assert!(rt.find("container-instance-count").is_none());
        assert!(rt.find("fleet-container-config-0").is_some());
        rt.update(|s, _| s.fleet.tab = crate::fleet_view::FleetTab::Available);
        rt.frame(0.0);
        assert!(rt.find("fleet-container-config-0").is_none());
        rt.update(|s, _| s.fleet.tab = crate::fleet_view::FleetTab::Enabled);
        rt.frame(0.0);
        assert!(rt.find("fleet-container-config-0").is_some());
    }

    #[tokio::test]
    async fn one_resource_uses_each_selected_hosts_architecture_and_retries_partial_saves() {
        let mut state = state();
        let c = &mut state.swarm_controls;
        c.image = TextEdit::new("example/research:latest");
        c.compute_hosts = vec![
            ComputeHost {
                id: "local".into(),
                name: "Example Windows server".into(),
                architecture: LinuxArchitecture::Amd64,
                engine: FleetContainerEngine::Docker,
            },
            ComputeHost {
                id: "remote-example".into(),
                name: "Example macOS server".into(),
                architecture: LinuxArchitecture::Arm64,
                engine: FleetContainerEngine::Docker,
            },
        ];
        c.container_hosts = vec!["local".into(), "remote-example".into()];
        let plan =
            container_registration_plan(c, FleetContainerEngine::Docker, Default::default(), false)
                .unwrap();
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].1.id, plan[1].1.id);
        assert_eq!(plan[0].1.image, plan[1].1.image);
        assert_eq!(plan[0].1.architecture, LinuxArchitecture::Amd64);
        assert_eq!(plan[1].1.architecture, LinuxArchitecture::Arm64);
        assert!(!plan[0].1.allow_auto_scaling);

        let partial = register_container_plan(plan.clone(), |host_id, _| async move {
            if host_id == "remote-example" {
                Err("App server unavailable".into())
            } else {
                Ok(())
            }
        })
        .await
        .unwrap_err();
        assert!(partial.contains("Saved on 1 app server(s); 1 failed"));
        assert!(partial.contains("Example macOS server"));
        assert!(
            register_container_plan(plan, |_, _| async { Ok(()) })
                .await
                .unwrap()
                .contains("saved on 2 app server(s)")
        );
        c.container_hosts.push("missing-example".into());
        assert!(
            container_registration_plan(c, FleetContainerEngine::Docker, Default::default(), false)
                .is_err()
        );
    }

    #[test]
    fn compatible_app_servers_use_their_reported_architecture() {
        let mut server = fleet_connection::local_placeholder();
        server.condition = "Online".into();
        server.cpu_architecture = FleetCpuArchitecture::Amd64 as i32;
        server.container_engine = FleetContainerEngine::Docker as i32;
        assert_eq!(
            compute_host(&server).unwrap().architecture,
            LinuxArchitecture::Amd64
        );
        server.cpu_architecture = FleetCpuArchitecture::Arm64 as i32;
        assert_eq!(
            compute_host(&server).unwrap().architecture,
            LinuxArchitecture::Arm64
        );
        server.cpu_architecture = FleetCpuArchitecture::Unknown as i32;
        assert!(compute_host(&server).is_none());
        server.cpu_architecture = FleetCpuArchitecture::Arm64 as i32;
        server.condition = "Offline".into();
        assert!(compute_host(&server).is_none());
    }

    #[test]
    fn podman_registration_selects_only_podman_hosts() {
        let mut state = state();
        let c = &mut state.swarm_controls;
        c.image = TextEdit::new("example/research:latest");
        c.compute_hosts = vec![
            ComputeHost {
                id: "local".into(),
                name: "Example Docker host".into(),
                architecture: LinuxArchitecture::Amd64,
                engine: FleetContainerEngine::Docker,
            },
            ComputeHost {
                id: "podman-example".into(),
                name: "Example Podman host".into(),
                architecture: LinuxArchitecture::Arm64,
                engine: FleetContainerEngine::Podman,
            },
        ];
        select_container_engine(&mut state, true);
        assert_eq!(state.swarm_controls.container_hosts, ["podman-example"]);
        let plan = container_registration_plan(
            &state.swarm_controls,
            FleetContainerEngine::Podman,
            Default::default(),
            true,
        )
        .unwrap();
        assert_eq!(plan[0].1.architecture, LinuxArchitecture::Arm64);
        assert!(plan[0].1.allow_auto_scaling);
        assert!(
            container_registration_plan(
                &state.swarm_controls,
                FleetContainerEngine::Docker,
                Default::default(),
                true,
            )
            .is_err()
        );
    }

    #[test]
    fn podman_host_is_selected_when_inventory_arrives_after_opening_form() {
        let mut state = state();
        state.fleet.add_resource_dialog_open = true;
        state.fleet.resource_type = crate::fleet_view::ComputeResourceType::Podman;
        select_container_engine(&mut state, true);
        assert!(state.swarm_controls.container_hosts.is_empty());
        let mut inventory = inventory_fixture(vec![], vec![]);
        inventory.compute_hosts = vec![ComputeHost {
            id: "podman-example".into(),
            name: "Example Podman host".into(),
            architecture: LinuxArchitecture::Amd64,
            engine: FleetContainerEngine::Podman,
        }];
        apply_inventory(&mut state, 0, Ok(inventory));
        assert_eq!(state.swarm_controls.container_hosts, ["podman-example"]);
    }

    #[test]
    fn app_server_dropdown_keeps_multiple_checked_hosts() {
        let mut state = state();
        state.primary_view = crate::PrimaryView::Fleet;
        state.fleet_section = crate::fleet_view::FleetSection::VirtualMachines;
        state.fleet.add_resource_dialog_open = true;
        state.swarm_controls.compute_hosts = vec![
            ComputeHost {
                id: "local".into(),
                name: "Example A".into(),
                architecture: LinuxArchitecture::Amd64,
                engine: FleetContainerEngine::Docker,
            },
            ComputeHost {
                id: "remote-example".into(),
                name: "Example macOS server".into(),
                architecture: LinuxArchitecture::Arm64,
                engine: FleetContainerEngine::Docker,
            },
        ];
        let mut runtime = Runtime::new(state, crate::view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (initial_selector, _) = runtime.presented("container-host-select").unwrap();
        let (image, _) = runtime.presented("container-image").unwrap();
        assert!(initial_selector[2] < image[2]);
        assert!((initial_selector[0] + initial_selector[2] - image[0] - image[2]).abs() < 2.0);
        let (x, y) = runtime.find("container-host-select").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.swarm_controls.container_host_menu_open);
        let (menu, _) = runtime.presented("selection-menu").unwrap();
        assert!(menu[2] < 300.0);
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.swarm_controls.container_hosts,
            ["local", "remote-example"]
        );
        assert!(runtime.state.swarm_controls.container_host_menu_open);
        runtime.frame(1.0);
        let (selected_selector, _) = runtime.presented("container-host-select").unwrap();
        assert!(
            selected_selector[2] > initial_selector[2],
            "initial width {} selected width {}",
            initial_selector[2],
            selected_selector[2]
        );
        assert!(selected_selector[2] < 260.0);
    }

    #[test]
    fn fleet_groups_mixed_architectures_under_one_resource() {
        let mut state = state();
        let mut second = state.swarm_controls.choices[0].clone();
        second.host_name = "Example macOS server".into();
        second.readiness.host_id = "remote-example".into();
        second.readiness.configuration.architecture = LinuxArchitecture::Arm64;
        state.swarm_controls.choices.push(second);
        let groups = grouped_configurations(&state.swarm_controls.choices);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].len(), 2);
        state.fleet.tab = crate::fleet_view::FleetTab::All;
        let mut runtime = Runtime::new(
            state,
            |state, _| col().children(fleet(state, state.appearance.style())),
            (700.0, 900.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("fleet-container-config-0").is_some());
        assert!(runtime.find("fleet-container-config-1").is_none());
    }

    #[test]
    fn partial_registration_keeps_draft_for_retry_and_success_closes_it() {
        let mut state = state();
        state.fleet.add_resource_dialog_open = true;
        state.swarm_controls.container_save_pending = true;
        state.swarm_controls.container_edit_locked = true;
        let draft_id = state.swarm_controls.container_draft_id.clone();
        finish_mutation(
            &mut state,
            0,
            Err("Example server unavailable".into()),
            Ok(inventory_fixture(vec![], vec![])),
        );
        assert!(state.fleet.add_resource_dialog_open);
        assert!(state.swarm_controls.container_edit_locked);
        assert_eq!(state.swarm_controls.container_draft_id, draft_id);
        assert_eq!(state.swarm_controls.error, "Example server unavailable");

        state.swarm_controls.container_save_pending = true;
        finish_mutation(
            &mut state,
            0,
            Ok("Registered on selected servers".into()),
            Ok(inventory_fixture(vec![], vec![])),
        );
        assert!(!state.fleet.add_resource_dialog_open);
        assert!(!state.swarm_controls.container_edit_locked);
        assert_eq!(state.swarm_controls.container_draft_id, draft_id);
    }
    #[test]
    fn reconnect_status_keeps_uncertain_work_and_saved_rule_distinct_from_completion() {
        use beale_contracts::swarms::*;
        let overview = ScanOverview {
            ended_at_ms: None,
            revision: 3,
            definition_id: "basic".into(),
            definition_revision: 1,
            leader_rule: "Coordinate research; delegate dedicated investigation.".into(),
            destinations: vec![Destination {
                host_id: "host-example".into(),
                configuration_id: "image-example".into(),
            }],
            pacing: vec![],
            agents: vec![beale_contracts::swarm_ui::AgentOverview {
                summary: AgentSummary {
                    name: String::new(),
                    id: "agent-example".into(),
                    parent_id: Some("leader-example".into()),
                    profile: ProfileRef {
                        id: "research_deputy".into(),
                        revision: 1,
                    },
                    role: Role::Deputy,
                    state: AgentState::Suspended,
                    revision: 2,
                },
                pending_assignments: 1,
                queued_wakes: 2,
                termination_unconfirmed: true,
                unknown_commands: 1,
                resumable: true,
            }],
        };
        let detail = beale_contracts::v1::SessionDetail {
            swarm_id: "basic".into(),
            swarm_overview_json: serde_json::to_string(&overview).unwrap(),
            pacing_warnings: vec!["Combined pacing is degraded".into()],
            ..Default::default()
        };
        let mut s = state();
        s.active_session = Some(detail);
        let mut rt = Runtime::new(
            s,
            |s, _| {
                session(
                    s.active_session.as_ref().unwrap(),
                    false,
                    s.appearance.style(),
                )
            },
            (700.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let texts = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect::<Vec<_>>()
            .join("\n");
        for expected in [
            "Termination unconfirmed",
            "2 queued wakes",
            "definition revision 1",
            "Global toggles",
            "degraded",
        ] {
            assert!(texts.contains(expected), "missing {expected}: {texts}");
        }
        assert!(!texts.contains("Completed"));
        rt.update(|s, _| {
            let d = s.active_session.as_mut().unwrap();
            let mut o: ScanOverview = serde_json::from_str(&d.swarm_overview_json).unwrap();
            o.agents[0].summary.state = AgentState::Completed;
            d.swarm_overview_json = serde_json::to_string(&o).unwrap();
        });
        rt.frame(0.0);
        let text = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!text.contains("Completed"));
        assert!(text.contains("Completion awaiting reconciliation"));
    }
    #[test]
    fn end_scan_follows_the_open_scan_state_not_the_overview_schema() {
        let running = r#"{"agents":[{"summary":{"state":"suspended"}}]}"#;
        let detail = |overview: &str| beale_contracts::v1::SessionDetail {
            summary: Some(beale_contracts::v1::SessionSummary {
                agent_name: String::new(),
                id: "scan-example".into(),
                ..Default::default()
            }),
            swarm_id: "basic".into(),
            swarm_overview_json: overview.into(),
            ..Default::default()
        };
        let texts = |detail: beale_contracts::v1::SessionDetail, ending: bool| {
            let mut s = state();
            s.active_session = Some(detail);
            s.swarm_ending = ending.then(|| "scan-example".to_owned());
            let mut rt = Runtime::new(
                s,
                |s, _| {
                    session(
                        s.active_session.as_ref().unwrap(),
                        crate::swarm_ending(s),
                        s.appearance.style(),
                    )
                },
                (700.0, 900.0),
                Env::new(true, 1.0),
            );
            rt.frame(0.0);
            rt.elements()
                .into_iter()
                .filter_map(|e| e.text)
                .collect::<Vec<_>>()
                .join(
                    "
",
                )
        };
        // An overview this build cannot fully parse still offers End scan.
        let newer = texts(detail(running), false);
        assert!(newer.contains("Swarm status unavailable"), "{newer}");
        assert!(newer.contains("End session"), "{newer}");
        assert!(texts(detail(running), true).contains("Ending session"));
        // An ended scan offers nothing to end, whatever its agents say.
        let ended = texts(
            detail(r#"{"ended_at_ms":1000,"agents":[{"summary":{"state":"suspended"}}]}"#),
            false,
        );
        assert!(!ended.contains("End session"), "{ended}");
        assert!(!texts(detail("not json"), false).contains("End session"));
    }
    #[test]
    fn session_overview_is_decoded_once_per_overview_change() {
        let decodes = || crate::SWARM_OVERVIEW_DECODES.with(std::cell::Cell::get);
        let s = crate::visual_preview::fixture("stage9-status");
        let start = decodes();
        let mut rt = Runtime::new(
            s,
            |s, _| {
                session(
                    s.active_session.as_ref().unwrap(),
                    crate::swarm_ending(s),
                    s.appearance.style(),
                )
            },
            (700.0, 900.0),
            Env::new(true, 1.0),
        );
        for _ in 0..3 {
            rt.frame(0.0);
        }
        // The End scan check and the status view share one decode.
        assert!(rt.find("session-end-swarm-scan").is_some());
        assert_eq!(decodes() - start, 1);
        rt.update(|s, _| {
            s.active_session.as_mut().unwrap().pacing_warnings = vec!["Synthetic warning".into()];
        });
        rt.frame(0.0);
        assert_eq!(decodes() - start, 1);
        rt.update(|s, _| {
            let d = s.active_session.as_mut().unwrap();
            let mut o: ScanOverview = serde_json::from_str(&d.swarm_overview_json).unwrap();
            o.ended_at_ms = Some(1000);
            d.swarm_overview_json = serde_json::to_string(&o).unwrap();
        });
        rt.frame(0.0);
        assert_eq!(decodes() - start, 2);
        assert!(rt.find("session-end-swarm-scan").is_none());
    }
    #[test]
    fn cleanup_claim_hides_keep_and_delete_and_pending_outputs_require_preview() {
        let mut s = state();
        s.swarm_controls.inventories.push(HostInventory {
            connection: "local".into(),
            name: "Example host".into(),
            allocations: vec![],
            environments: vec![RetainedEnvironment {
                instance: "instance-example".into(),
                leader: "leader-example".into(),
                scan: "scan-example".into(),
                agent: "agent-example".into(),
                generation: 1,
                ended_at_ms: Some(1000),
                deadline_ms: Some(2000),
                keep: false,
                references: Default::default(),
                pending_outputs: ["output-example".into()].into_iter().collect(),
                termination_confirmed: true,
                checkpoint_confirmed: true,
                deletion: DeletionStep::Retained,
            }],
        });
        let mut rt = Runtime::new(
            s,
            |s, _| col().children(fleet(s, s.appearance.style())),
            (700.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("environment-delete-instance-example").is_none());
        assert!(rt.find("environment-discard-instance-example").is_some());
        rt.update(|s, _| {
            s.swarm_controls.inventories[0].environments[0].deletion = DeletionStep::Claimed
        });
        rt.frame(0.0);
        assert!(rt.find("environment-keep-instance-example").is_none());
        assert!(rt.find("environment-discard-instance-example").is_none());
    }
    fn resolve_fixture(state: &mut State, group: &str) {
        let context = account_context(state).unwrap();
        let snapshot = AccountingSnapshot {
            binding: Some(AccountBinding {
                group_id: group.into(),
                provider_id: format!("provider-{}", context.model.provider.id() as i32),
                owner_host_id: "host-example".into(),
                generation: 1,
                participants: vec!["host-example".into()],
                limited_identity: true,
            }),
            ..Default::default()
        };
        apply_account_resolution(
            state,
            state.swarm_controls.account_epoch,
            context,
            Ok(snapshot),
        );
    }
    #[test]
    fn resolved_accounts_are_fenced_by_provider_host_and_request_generation() {
        let mut s = state();
        resolve_fixture(&mut s, "account-example");
        let context = s.swarm_controls.account_context.clone().unwrap();
        let snapshot = s.swarm_controls.account.clone().unwrap();
        s.auth_status[crate::Provider::Anthropic.index()].api_key = true;
        s.model_catalogs[crate::catalog_index(
            crate::Provider::Anthropic,
            beale_contracts::v1::AuthMethod::ApiKey,
        )] = Some(crate::provider_models::ModelCatalog {
            models: vec![crate::provider_models::ModelEntry {
                id: "example-model".into(),
                name: "Example".into(),
            }],
            lead: "example-model".into(),
            small: "example-model".into(),
        });
        s.new_research_model = Some(crate::new_research::ModelSelection {
            provider: crate::Provider::Anthropic,
            method: beale_contracts::v1::AuthMethod::ApiKey,
            id: "example-model".into(),
        });
        assert!(resolved_account(&s).is_err());
        save_binding(&mut s);
        assert!(s.swarm_controls.error.contains("current host and provider"));
        s.swarm_controls.pace_amount = TextEdit::new("1");
        add_pacing(&mut s);
        assert!(s.swarm_controls.pacing.is_empty());
        s.new_research_model = Some(context.model.clone());
        s.swarm_controls.account_host = "second-host".into();
        s.swarm_controls.account = None;
        s.swarm_controls.busy = true;
        apply_account_resolution(&mut s, 0, context.clone(), Ok(snapshot.clone()));
        assert!(s.swarm_controls.account.is_none());
        assert!(!s.swarm_controls.busy);
        s.swarm_controls.account_host = context.host.clone();
        s.swarm_controls.account_epoch = 1;
        apply_account_resolution(&mut s, 0, context.clone(), Ok(snapshot.clone()));
        assert!(s.swarm_controls.account.is_none());
        apply_account_resolution(&mut s, 1, context, Ok(snapshot));
        assert!(resolved_account(&s).is_ok());
        s.swarm_controls.group = TextEdit::new("unsaved-group-example");
        add_pacing(&mut s);
        assert!(s.swarm_controls.pacing.is_empty());
    }
    fn allocation_fixture(domain: &str) -> Allocation {
        use swarm_allocation::*;
        Allocation {
            request: AllocationRequest {
                version: 1,
                id: format!("{domain}-allocation"),
                leader: "leader-example".into(),
                scan: "scan-example".into(),
                agent: format!("{domain}-agent"),
                branch: "branch-example".into(),
                domain: domain.into(),
                configuration: format!("{domain}-config"),
                configuration_revision: 1,
                allow_auto_scaling: true,
                instance: format!("{domain}-instance"),
                memory: DEFAULT_MEMORY,
                storage: vec![StorageDemand {
                    pool: "disk-example".into(),
                    key: format!("{domain}-private"),
                    bytes: DEFAULT_STORAGE,
                }],
                storage_reserve: STORAGE_RESERVE,
                release_parent: None,
                processing_result: false,
            },
            phase: AllocationPhase::Retained,
            prepared: false,
            execution: None,
            created_at_ms: 1000,
            reservation_deadline_ms: 2000,
            reason: None,
            sequence: 1,
        }
    }
    fn inventory_fixture(
        allocations: Vec<Allocation>,
        environments: Vec<RetainedEnvironment>,
    ) -> InventorySnapshot {
        InventorySnapshot {
            hosts: vec![],
            compute_hosts: vec![],
            choices: vec![],
            inventories: vec![HostInventory {
                connection: "local".into(),
                name: "Example host".into(),
                allocations,
                environments,
            }],
            error: String::new(),
        }
    }
    #[tokio::test]
    async fn retention_reloads_cleanup_winner_after_rejection_and_lost_response() {
        use beale_storage::{HostDatabase, fleet_allocation::AllocationStore};
        use swarm_allocation::*;
        for lost in [false, true] {
            let root = std::env::temp_dir().join(format!(
                "beale-ui-retention-example-{}",
                uuid::Uuid::new_v4()
            ));
            let store = AllocationStore::open(HostDatabase::open(&root).unwrap()).unwrap();
            let allocation = allocation_fixture("docker");
            let capacity = Capacity {
                domain: "docker".into(),
                observed_at_ms: 1000,
                available_memory: RAM_FLOOR + DEFAULT_MEMORY + 1,
                storage: std::collections::BTreeMap::from([(
                    "disk-example".into(),
                    STORAGE_RESERVE + DEFAULT_STORAGE * 8,
                )]),
                measured_memory: Default::default(),
                measured_storage: Default::default(),
            };
            store
                .enqueue(allocation.request.clone(), &capacity, 1000)
                .unwrap();
            store.admit_next(&capacity, 1000).unwrap().unwrap();
            store.confirm_stopped(&allocation.request.id, true).unwrap();
            let environment = store.environment(&allocation.request.instance).unwrap();
            let stale = store
                .retention(
                    &environment.instance,
                    environment.generation,
                    RetentionAction::End {
                        ended_at_ms: 1000,
                        retention_seconds: 0,
                    },
                    1000,
                )
                .unwrap();
            let mut s = state();
            apply_inventory(
                &mut s,
                0,
                Ok(inventory_fixture(
                    store.allocations().unwrap(),
                    vec![stale.clone()],
                )),
            );
            let (result, inventory) = mutate_and_reload(
                async {
                    store
                        .retention(
                            &stale.instance,
                            stale.generation,
                            RetentionAction::ClaimDelete { now: true },
                            1001,
                        )
                        .unwrap();
                    if lost {
                        Err("Synthetic response lost after commit".into())
                    } else {
                        store
                            .retention(
                                &stale.instance,
                                stale.generation,
                                RetentionAction::Keep { value: true },
                                1002,
                            )
                            .map(|_| "Unexpected Keep".into())
                            .map_err(|_| "Synthetic stale generation rejection".into())
                    }
                },
                || async {
                    Ok(inventory_fixture(
                        store.allocations().unwrap(),
                        store.environments().unwrap(),
                    ))
                },
            )
            .await;
            assert!(result.is_err());
            finish_mutation(&mut s, 0, result, inventory);
            assert!(!s.swarm_controls.error.is_empty());
            assert_eq!(
                s.swarm_controls.inventories[0].environments[0].deletion,
                DeletionStep::Claimed
            );
            let mut rt = Runtime::new(
                s,
                |s, _| col().children(fleet(s, s.appearance.style())),
                (700.0, 900.0),
                Env::new(true, 1.0),
            );
            rt.frame(0.0);
            assert!(rt.find("environment-keep-docker-instance").is_none());
            assert!(rt.find("environment-delete-docker-instance").is_none());
            assert!(
                rt.elements()
                    .iter()
                    .filter_map(|e| e.text.as_ref())
                    .any(|t| t.contains("Deletion in progress"))
            );
            drop(store);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn mutation_refresh_is_ordered_and_keeps_both_failure_messages() {
        let mut s = state();
        s.swarm_controls.inventory_epoch = 2;
        s.swarm_controls.inventory_mutating = true;
        s.swarm_controls.busy = true;
        refresh(&mut s);
        assert!(s.swarm_controls.refresh_pending);
        assert_eq!(s.swarm_controls.inventory_epoch, 2);
        apply_inventory(
            &mut s,
            1,
            Ok(inventory_fixture(
                vec![allocation_fixture("native")],
                vec![],
            )),
        );
        assert!(s.swarm_controls.inventories.is_empty());
        finish_mutation(
            &mut s,
            2,
            Err("Synthetic mutation rejection".into()),
            Err("Synthetic refresh outage".into()),
        );
        assert_eq!(s.swarm_controls.error, "Synthetic mutation rejection");
        assert_eq!(s.swarm_controls.refresh_error, "Synthetic refresh outage");
        assert!(!s.swarm_controls.inventory_mutating);
    }
    #[test]
    fn periodic_poll_during_a_load_does_not_queue_a_rerun() {
        let mut s = state();
        s.swarm_controls.loading = true;
        s.swarm_controls.inventory_epoch = 5;
        poll(&mut s);
        assert!(!s.swarm_controls.refresh_pending);
        assert_eq!(s.swarm_controls.inventory_epoch, 5);
        s.swarm_controls.loading = false;
        s.swarm_controls.inventory_mutating = true;
        poll(&mut s);
        assert!(!s.swarm_controls.refresh_pending);
        // An explicit refresh is still queued behind the in-flight work.
        refresh(&mut s);
        assert!(s.swarm_controls.refresh_pending);
        assert_eq!(s.swarm_controls.inventory_epoch, 5);
    }
    #[tokio::test]
    async fn inventory_hosts_are_fetched_in_parallel_with_a_bound_and_keep_order() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let calls = Arc::new(AtomicUsize::new(0));
        let mut targets = (0..9)
            .map(|index| {
                (
                    format!("host-{index}"),
                    format!("Example {index}"),
                    Ok(index),
                )
            })
            .collect::<Vec<_>>();
        targets.insert(
            3,
            (
                "host-offline".into(),
                "Offline example".into(),
                Err("Synthetic probe failure".into()),
            ),
        );
        let started = std::time::Instant::now();
        let results = for_each_host(targets, INVENTORY_CONCURRENCY, |index: usize| {
            let (active, peak, calls) = (active.clone(), peak.clone(), calls.clone());
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                active.fetch_sub(1, Ordering::SeqCst);
                Ok(index * 10)
            }
        })
        .await;
        assert_eq!(calls.load(Ordering::SeqCst), 9);
        assert_eq!(peak.load(Ordering::SeqCst), INVENTORY_CONCURRENCY);
        assert!(started.elapsed() < std::time::Duration::from_millis(9 * 40));
        assert_eq!(results.len(), 10);
        assert_eq!(results[3].0, "host-offline");
        assert_eq!(results[3].2, Err("Synthetic probe failure".to_owned()));
        assert_eq!(results[9].0, "host-8");
        assert_eq!(results[9].2, Ok(80));
    }
    #[test]
    fn native_only_inventory_keeps_container_empty_state() {
        let mut s = state();
        s.fleet_section = crate::fleet_view::FleetSection::VirtualMachines;
        s.fleet.tab = crate::fleet_view::FleetTab::Enabled;
        apply_inventory(
            &mut s,
            0,
            Ok(inventory_fixture(
                vec![allocation_fixture("native")],
                vec![],
            )),
        );
        let mut rt = Runtime::new(
            s,
            |s, _| col().children(crate::fleet_view::render(s, s.appearance.style(), 840.0)),
            (840.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .filter_map(|e| e.text.as_ref())
                .any(|t| t.contains("No container configurations or instances"))
        );
    }
    #[test]
    fn container_filter_excludes_native_allocations_but_all_retains_native_controls() {
        let mut s = state();
        let allocations = vec![allocation_fixture("native"), allocation_fixture("docker")];
        let environments = allocations
            .iter()
            .map(|a| RetainedEnvironment {
                instance: a.request.instance.clone(),
                leader: "leader-example".into(),
                scan: "scan-example".into(),
                agent: a.request.agent.clone(),
                generation: 1,
                ended_at_ms: Some(1000),
                deadline_ms: Some(2000),
                keep: false,
                references: Default::default(),
                pending_outputs: Default::default(),
                termination_confirmed: true,
                checkpoint_confirmed: true,
                deletion: DeletionStep::Retained,
            })
            .collect();
        apply_inventory(&mut s, 0, Ok(inventory_fixture(allocations, environments)));
        let mut rt = Runtime::new(
            s,
            |s, _| col().children(fleet(s, s.appearance.style())),
            (700.0, 1000.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("environment-keep-native-instance").is_some());
        assert!(
            rt.elements()
                .iter()
                .filter_map(|e| e.text.as_ref())
                .any(|t| t.contains("Native local (no OS isolation)"))
        );
        rt.update(|s, _| s.fleet.tab = crate::fleet_view::FleetTab::Enabled);
        rt.frame(1.0);
        rt.frame(2.0);
        assert!(rt.find("environment-keep-native-instance").is_none());
        assert!(rt.find("environment-keep-docker-instance").is_some());
        assert!(
            !rt.elements()
                .iter()
                .filter_map(|e| e.text.as_ref())
                .any(|t| t.contains("native-instance"))
        );
        rt.update(|s, _| s.fleet.tab = crate::fleet_view::FleetTab::Available);
        rt.frame(0.0);
        assert!(rt.find("environment-keep-docker-instance").is_none());
    }
}
