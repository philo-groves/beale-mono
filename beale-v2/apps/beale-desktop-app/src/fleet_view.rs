use crate::design::{FadeText, SIDENAV_ACTIVE_FOREGROUND};
use beale_contracts::swarm_container::ComputeUsage;
use beale_contracts::v1::{FleetPairingAdminAction, FleetPairingStatus};
use qrcodegen::{QrCode, QrCodeEcc};
use rune::{Color, El, Icon, Pixels, ScrollSpec, TextEdit, col, el, icon, row, text, text_input};

use crate::{
    AUTH_HANDLE, ConnectionStatus, PrimaryView, SelectionMenu, State, ThemeStyle, ViewLocation,
    extensions_view::{workspace_scope_button, workspace_scope_label},
    fleet_connection::{
        self, FleetServer, Mutation, MutationResult, ResearchToolHost, ResearchToolMutation,
        TailnetDevice, VirtualMachineItem, VirtualMachineMutation,
    },
    form_button,
    form_controls::toggle_button,
    icons::{
        CHECK, CHEVRON_DOWN, CHEVRON_UP, FLEET, FLEET_APPLE, FLEET_LINUX, FLEET_QR,
        FLEET_VIRTUAL_MACHINE, FLEET_WINDOWS, INFO, PLUS, VM_RUN, VM_RUN_FILLED, WRENCH,
    },
    modal_dialog, ui_font,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum FleetSection {
    #[default]
    AppServers,
    VirtualMachines,
    ResearchTools,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum FleetTab {
    #[default]
    All,
    Available,
    Enabled,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ComputeResourceType {
    #[default]
    Docker,
    Podman,
    HyperV,
    Tart,
}

impl ComputeResourceType {
    const ALL: [Self; 4] = [Self::Docker, Self::Podman, Self::HyperV, Self::Tart];

    fn label(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
            Self::HyperV => "Hyper-V",
            Self::Tart => "Tart",
        }
    }

    fn selector_width(self) -> f32 {
        // Horizontal padding, two icons, two gaps, and borders surround the label.
        (rune::text::measure(self.label(), &[], ui_font(14.0, 400.0), None).0 + 70.0).ceil()
    }

    fn menu_width(self) -> f32 {
        let option_width = Self::ALL
            .into_iter()
            .map(|kind| rune::text::measure(kind.label(), &[], ui_font(14.0, 400.0), None).0)
            .fold(0.0_f32, f32::max);
        self.selector_width().max((option_width + 56.0).ceil())
    }
}

impl FleetTab {
    const ALL: [Self; 3] = [Self::All, Self::Available, Self::Enabled];

    fn label(self, section: FleetSection) -> &'static str {
        match self {
            Self::All => match section {
                FleetSection::AppServers => "All App Servers",
                FleetSection::VirtualMachines => "All Compute Resources",
                FleetSection::ResearchTools => "All Research Tools",
            },
            Self::Available if section == FleetSection::ResearchTools => "Recommended",
            Self::Enabled if section == FleetSection::ResearchTools => "Priority",
            Self::Available if section == FleetSection::VirtualMachines => "VMs",
            Self::Available => "Available",
            Self::Enabled if section == FleetSection::VirtualMachines => "Containers",
            Self::Enabled => "Enabled",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "fleet-tab-all",
            Self::Available => "fleet-tab-available",
            Self::Enabled => "fleet-tab-enabled",
        }
    }
}

pub(crate) struct FleetState {
    pub(crate) tab: FleetTab,
    tabs: [FleetTab; 3],
    local: FleetServer,
    servers: Vec<FleetServer>,
    virtual_machines: Vec<VirtualMachineItem>,
    pub(crate) add_resource_dialog_open: bool,
    pub(crate) resource_type: ComputeResourceType,
    pub(crate) resource_type_open: bool,
    pub(crate) resource_usage: ComputeUsage,
    pub(crate) allow_auto_scaling: bool,
    guest_username: TextEdit,
    guest_password: TextEdit,
    pub(crate) usage_menu_open: bool,
    pub(crate) vm_menu_open: bool,
    selected_vm: Option<(String, String)>,
    vm_loading: bool,
    vm_busy: bool,
    vm_error: String,
    vm_generation: u64,
    tool_hosts: Vec<ResearchToolHost>,
    selected_tool_host_id: String,
    tools_loading: bool,
    tools_busy: bool,
    tools_error: String,
    tools_generation: u64,
    loading: bool,
    busy: bool,
    error: String,
    generation: u64,
    status_loading: bool,
    last_status_check: Option<std::time::Instant>,
    pub(crate) connect_dialog_open: bool,
    endpoint_edit: TextEdit,
    code_edit: TextEdit,
    display_name_edit: TextEdit,
    pub(crate) import_dialog_open: bool,
    import_devices: Vec<TailnetDevice>,
    import_loading: bool,
    import_error: String,
    import_selected: Option<String>,
    import_port_edit: TextEdit,
    import_code_edit: TextEdit,
    import_generation: u64,
    pub(crate) details_id: Option<String>,
    details_name_edit: TextEdit,
    remove_confirm: bool,
    pub(crate) qr_dialog_open: bool,
    qr_pixels: Option<Pixels>,
    qr_loading: bool,
    qr_error: String,
    qr_generation: u64,
    pairing: Option<FleetPairingStatus>,
    pairing_busy: bool,
    pairing_error: String,
    pairing_confirm: Option<FleetPairingAdminAction>,
}

impl Default for FleetState {
    fn default() -> Self {
        Self {
            tab: FleetTab::All,
            tabs: [FleetTab::All; 3],
            local: fleet_connection::local_placeholder(),
            servers: Vec::new(),
            virtual_machines: Vec::new(),
            add_resource_dialog_open: false,
            resource_type: ComputeResourceType::Docker,
            resource_type_open: false,
            resource_usage: ComputeUsage::default(),
            allow_auto_scaling: false,
            guest_username: TextEdit::new(""),
            guest_password: TextEdit::new("").secure(),
            usage_menu_open: false,
            vm_menu_open: false,
            selected_vm: None,
            vm_loading: false,
            vm_busy: false,
            vm_error: String::new(),
            vm_generation: 0,
            tool_hosts: Vec::new(),
            selected_tool_host_id: "local".to_owned(),
            tools_loading: false,
            tools_busy: false,
            tools_error: String::new(),
            tools_generation: 0,
            loading: false,
            busy: false,
            error: String::new(),
            generation: 0,
            status_loading: false,
            last_status_check: None,
            connect_dialog_open: false,
            endpoint_edit: TextEdit::new(""),
            code_edit: TextEdit::new(""),
            display_name_edit: TextEdit::new(""),
            import_dialog_open: false,
            import_devices: Vec::new(),
            import_loading: false,
            import_error: String::new(),
            import_selected: None,
            import_port_edit: TextEdit::new("43832"),
            import_code_edit: TextEdit::new(""),
            import_generation: 0,
            details_id: None,
            details_name_edit: TextEdit::new(""),
            remove_confirm: false,
            qr_dialog_open: false,
            qr_pixels: None,
            qr_loading: false,
            qr_error: String::new(),
            qr_generation: 0,
            pairing: None,
            pairing_busy: false,
            pairing_error: String::new(),
            pairing_confirm: None,
        }
    }
}

impl FleetSection {
    const ALL: [Self; 3] = [Self::AppServers, Self::VirtualMachines, Self::ResearchTools];

    fn index(self) -> usize {
        match self {
            Self::AppServers => 0,
            Self::VirtualMachines => 1,
            Self::ResearchTools => 2,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::AppServers => "App Servers",
            Self::VirtualMachines => "Compute Resources",
            Self::ResearchTools => "Research Tools",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::AppServers => "fleet-app-servers",
            Self::VirtualMachines => "fleet-virtual-machines",
            Self::ResearchTools => "fleet-research-tools",
        }
    }

    fn glyph(self) -> &'static Icon {
        match self {
            Self::AppServers => &FLEET,
            Self::VirtualMachines => &FLEET_VIRTUAL_MACHINE,
            Self::ResearchTools => &WRENCH,
        }
    }
}

impl FleetState {
    pub(crate) fn has_local_issue(&self) -> bool {
        matches!(self.local.condition.as_str(), "Offline" | "Issue")
    }

    pub(crate) fn has_remote_issue(&self) -> bool {
        self.servers
            .iter()
            .any(|server| server.enabled && server.condition != "Online")
    }

    pub(crate) fn preview_fixture(&mut self) {
        self.local.host_name = "example-research-host".into();
        self.local.display_name = "Example research host".into();
        self.local.condition = "Connected".into();
        self.local.os_name = "Windows".into();
        self.local.os_vendor = "Microsoft".into();
        self.virtual_machines.push(VirtualMachineItem {
            host_id: "local".into(),
            host_name: "Example research host".into(),
            machine: beale_contracts::v1::FleetVirtualMachine {
                id: "example-vm".into(),
                name: "Example analysis environment".into(),
                provider: "Hyper-V".into(),
                state: "Off".into(),
                generation: 2,
                enabled: true,
                all_workspaces: true,
                registered: true,
                ..Default::default()
            },
        });
        self.tool_hosts.push(ResearchToolHost {
            id: "local".into(),
            name: "Example research host".into(),
            tools: beale_contracts::research_tools::CATALOG
                .iter()
                .filter(|tool| {
                    beale_contracts::research_tools::available_on(tool.id, std::env::consts::OS)
                })
                .map(|tool| beale_contracts::v1::FleetResearchTool {
                    id: tool.id.into(),
                    name: tool.name.into(),
                    category: tool.category.into(),
                    description: tool.description.into(),
                    preference: if tool.id == "ripgrep" {
                        1
                    } else if tool.id == "ghidra" {
                        2
                    } else {
                        0
                    },
                })
                .collect(),
        });
    }

    pub(crate) fn vm_scope_enabled(&self, index: usize) -> bool {
        self.virtual_machines
            .get(index)
            .is_some_and(|item| item.machine.enabled)
    }

    pub(crate) fn tab_for(&self, section: FleetSection) -> FleetTab {
        self.tabs[section.index()]
    }

    pub(crate) fn select_tab(&mut self, section: FleetSection, tab: FleetTab) {
        self.tabs[section.index()] = tab;
        self.tab = tab;
    }
}

pub(crate) fn sidenav(state: &State, width: f32, theme: ThemeStyle<'_>) -> El {
    let mut items = col().w_full().gap(2.0);
    for section in FleetSection::ALL {
        let active = state.fleet_section == section;
        items = items.child(
            row()
                .key(section.key())
                .role("button")
                .label(section.label())
                .w_full()
                .h(crate::design::SIDENAV_ROW_HEIGHT)
                .px(8.0)
                .center_y()
                .gap(12.0)
                .radius(8.0)
                .fill(if active {
                    theme.color("#282828")
                } else {
                    Color::TRANSPARENT
                })
                .hover(theme.color("#303030"))
                .on_press(move |state: &mut State| {
                    state.navigate_to(ViewLocation::Fleet(section, state.fleet.tab_for(section)));
                })
                .child(icon(section.glyph(), 16.0).color(theme.color(if active {
                    SIDENAV_ACTIVE_FOREGROUND
                } else {
                    "#bdbdbd"
                })))
                .child(
                    text(section.label())
                        .font(ui_font(14.0, if active { 550.0 } else { 400.0 }))
                        .color(theme.color(if active {
                            SIDENAV_ACTIVE_FOREGROUND
                        } else {
                            "#c8c8c8"
                        })),
                ),
        );
    }
    col()
        .key("fleet-sidenav")
        .role("navigation")
        .label("Hive sections")
        .w(width)
        .px(8.0)
        .pt(10.0)
        .child(items)
}

pub(crate) fn start_load(state: &mut State) {
    if state.primary_view == PrimaryView::Fleet
        && state.fleet_section == FleetSection::ResearchTools
    {
        start_research_tools_load(state);
        return;
    }
    if state.primary_view == PrimaryView::Fleet
        && state.fleet_section == FleetSection::VirtualMachines
    {
        // Periodic and navigation loads never queue a back-to-back re-run.
        crate::swarm_controls::poll(state);
        start_virtual_machine_load(state);
        return;
    }
    if state.primary_view != PrimaryView::Fleet
        || state.fleet_section != FleetSection::AppServers
        || state.fleet.loading
        || state.fleet.busy
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.fleet.loading = true;
    state.fleet.generation = state.fleet.generation.wrapping_add(1);
    let generation = state.fleet.generation;
    std::thread::spawn(move || {
        let result = (|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize Hive connection.".to_owned())?;
            runtime.block_on(fleet_connection::load())
        })();
        handle.update(move |state, _| {
            if state.fleet.generation != generation {
                return;
            }
            state.fleet.loading = false;
            match result {
                Ok(snapshot) => {
                    state.fleet.local = snapshot.local;
                    state.fleet.servers = snapshot.servers;
                    state.fleet.error = snapshot.sync_error;
                }
                Err(error) => state.fleet.error = error,
            }
        });
    });
}

pub(crate) fn poll_status(state: &mut State) {
    if state.fleet.status_loading
        || state.fleet.loading
        || state.fleet.busy
        || (state.primary_view == PrimaryView::Fleet
            && state.fleet_section == FleetSection::AppServers)
        || state
            .fleet
            .last_status_check
            .is_some_and(|checked| checked.elapsed() < std::time::Duration::from_secs(15))
    {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.fleet.status_loading = true;
    state.fleet.last_status_check = Some(std::time::Instant::now());
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize Hive connection.".to_owned())
            .and_then(|runtime| runtime.block_on(fleet_connection::load()));
        handle.update(move |state, _| {
            state.fleet.status_loading = false;
            if !state.fleet.busy
                && !state.fleet.loading
                && !(state.primary_view == PrimaryView::Fleet
                    && state.fleet_section == FleetSection::AppServers)
                && let Ok(snapshot) = result
            {
                state.fleet.local = snapshot.local;
                state.fleet.servers = snapshot.servers;
            }
        });
    });
}

fn start_virtual_machine_load(state: &mut State) {
    if state.fleet.vm_loading || state.fleet.vm_busy {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.fleet.vm_loading = true;
    state.fleet.vm_generation = state.fleet.vm_generation.wrapping_add(1);
    let generation = state.fleet.vm_generation;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map(|runtime| runtime.block_on(fleet_connection::load_virtual_machines()));
        handle.update(move |state, _| {
            if state.fleet.vm_generation != generation {
                return;
            }
            state.fleet.vm_loading = false;
            match result {
                Ok(snapshot) => {
                    state.fleet.virtual_machines = snapshot.items;
                    state.fleet.servers = snapshot.servers;
                    state.fleet.vm_error = snapshot.error;
                }
                Err(_) => state.fleet.vm_error = "Could not initialize VM inventory.".to_owned(),
            }
        });
    });
}

fn start_research_tools_load(state: &mut State) {
    if state.fleet.tools_loading || state.fleet.tools_busy {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.fleet.tools_loading = true;
    state.fleet.tools_generation = state.fleet.tools_generation.wrapping_add(1);
    let generation = state.fleet.tools_generation;
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map(|runtime| runtime.block_on(fleet_connection::load_research_tools()));
        handle.update(move |state, _| {
            if state.fleet.tools_generation != generation {
                return;
            }
            state.fleet.tools_loading = false;
            match result {
                Ok(snapshot) => {
                    state.fleet.tool_hosts = snapshot.hosts;
                    state.fleet.tools_error = snapshot.error;
                    if !state
                        .fleet
                        .tool_hosts
                        .iter()
                        .any(|host| host.id == state.fleet.selected_tool_host_id)
                        && let Some(host) = state.fleet.tool_hosts.first()
                    {
                        state.fleet.selected_tool_host_id = host.id.clone();
                    }
                }
                Err(_) => {
                    state.fleet.tools_error = "Could not initialize research tools.".to_owned()
                }
            }
        });
    });
}

fn start_research_tool_mutation(state: &mut State, action: ResearchToolMutation) {
    if state.fleet.tools_busy {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.fleet.tools_error = "Desktop is not ready.".to_owned();
        return;
    };
    state.fleet.tools_busy = true;
    state.fleet.tools_error.clear();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize research tool settings.".to_owned())
            .and_then(|runtime| runtime.block_on(fleet_connection::mutate_research_tool(action)));
        handle.update(move |state, _| {
            state.fleet.tools_busy = false;
            match result {
                Ok(()) => start_research_tools_load(state),
                Err(error) => state.fleet.tools_error = error,
            }
        });
    });
}

fn start_virtual_machine_mutation(state: &mut State, action: VirtualMachineMutation) {
    if state.fleet.vm_busy {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.fleet.vm_error = "Desktop is not ready.".to_owned();
        return;
    };
    state.fleet.vm_busy = true;
    state.fleet.vm_error.clear();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize VM settings.".to_owned())
            .and_then(|runtime| runtime.block_on(fleet_connection::mutate_virtual_machine(action)));
        handle.update(move |state, _| {
            state.fleet.vm_busy = false;
            match result {
                Ok(()) => start_virtual_machine_load(state),
                Err(error) => state.fleet.vm_error = error,
            }
        });
    });
}

fn virtual_machine_mutation(item: &VirtualMachineItem) -> VirtualMachineMutation {
    VirtualMachineMutation {
        host_id: item.host_id.clone(),
        id: item.machine.id.clone(),
        enabled: item.machine.enabled,
        all_workspaces: item.machine.all_workspaces,
        workspace_ids: item.machine.workspace_ids.clone(),
        can_run: item.machine.can_run,
        used_for_discovery: item.machine.used_for_discovery,
        used_for_validation: item.machine.used_for_validation,
        allow_auto_scaling: item.machine.allow_auto_scaling,
        guest_username: String::new(),
        guest_password: String::new(),
    }
}

pub(crate) fn vm_workspace_scope_items(
    state: &State,
    index: usize,
) -> Vec<crate::in_place_menu::MenuItem> {
    let Some(item) = state
        .fleet
        .virtual_machines
        .get(index)
        .filter(|item| item.machine.enabled)
    else {
        return Vec::new();
    };
    std::iter::once(crate::in_place_menu::MenuItem {
        value: String::new(),
        label: "All Workspaces".to_owned(),
        detail: None,
        selected: item.machine.all_workspaces,
    })
    .chain(
        state
            .workspaces
            .iter()
            .map(|workspace| crate::in_place_menu::MenuItem {
                value: workspace.id.clone(),
                label: workspace.name.clone(),
                detail: None,
                selected: item.machine.workspace_ids.contains(&workspace.id),
            }),
    )
    .collect()
}

pub(crate) fn select_vm_workspace_scope(state: &mut State, index: usize, value: &str) {
    let Some(item) = state
        .fleet
        .virtual_machines
        .get(index)
        .filter(|item| item.machine.enabled)
    else {
        return;
    };
    let (all_workspaces, workspace_ids) = if value.is_empty() {
        (true, Vec::new())
    } else {
        if !state
            .workspaces
            .iter()
            .any(|workspace| workspace.id == value)
        {
            return;
        }
        let mut ids = if item.machine.all_workspaces {
            Vec::new()
        } else {
            item.machine.workspace_ids.clone()
        };
        if let Some(position) = ids.iter().position(|id| id == value) {
            ids.remove(position);
        } else {
            ids.push(value.to_owned());
        }
        (false, ids)
    };
    let mut action = virtual_machine_mutation(item);
    action.all_workspaces = all_workspaces;
    action.workspace_ids = workspace_ids;
    start_virtual_machine_mutation(state, action);
}

fn start_mutation(state: &mut State, action: Mutation) {
    if state.fleet.busy {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.fleet.error = "Desktop is not ready.".to_owned();
        return;
    };
    state.fleet.busy = true;
    let import_connect =
        state.fleet.import_dialog_open && matches!(&action, Mutation::Connect { .. });
    state.fleet.loading = false;
    state.fleet.generation = state.fleet.generation.wrapping_add(1);
    state.fleet.error.clear();
    let generation = state.fleet.generation;
    std::thread::spawn(move || {
        let result = (|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize Hive connection.".to_owned())?;
            runtime.block_on(fleet_connection::mutate(action))
        })();
        handle.update(move |state, _| {
            if state.fleet.generation != generation {
                return;
            }
            state.fleet.busy = false;
            match result {
                Ok(MutationResult::Saved(server)) => {
                    let server = *server;
                    if let Some(saved) = state
                        .fleet
                        .servers
                        .iter_mut()
                        .find(|saved| saved.id == server.id)
                    {
                        *saved = server;
                    } else {
                        state.fleet.servers.push(server);
                    }
                    state.fleet.connect_dialog_open = false;
                    state.fleet.import_dialog_open = false;
                    state.fleet.import_selected = None;
                    state.fleet.import_code_edit.clear();
                    state.fleet.endpoint_edit.clear();
                    state.fleet.code_edit.clear();
                    state.fleet.display_name_edit.clear();
                    state.fleet.details_id = None;
                    state.fleet.remove_confirm = false;
                    start_load(state);
                }
                Ok(MutationResult::Removed(id)) => {
                    state.fleet.servers.retain(|server| server.id != id);
                    state.fleet.details_id = None;
                    state.fleet.remove_confirm = false;
                }
                Ok(MutationResult::LocalName(display_name)) => {
                    state.fleet.local.display_name = display_name;
                    state.fleet.details_id = None;
                }
                Err(error) if import_connect => state.fleet.import_error = error,
                Err(error) => state.fleet.error = error,
            }
        });
    });
}

pub(crate) fn start_import(state: &mut State) {
    if state.fleet.busy {
        return;
    }
    state.fleet.import_dialog_open = true;
    state.fleet.import_loading = true;
    state.fleet.import_error.clear();
    state.fleet.import_devices.clear();
    state.fleet.import_selected = None;
    state.fleet.import_code_edit.clear();
    state.fleet.import_port_edit = TextEdit::new(
        std::env::var("BEALE_V2_FLEET_HTTPS_PORT").unwrap_or_else(|_| "43832".to_owned()),
    );
    state.fleet.import_generation = state.fleet.import_generation.wrapping_add(1);
    let generation = state.fleet.import_generation;
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.fleet.import_loading = false;
        state.fleet.import_error = "Desktop is not ready.".to_owned();
        return;
    };
    std::thread::spawn(move || {
        let result = (|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not initialize Tailscale import.".to_owned())?;
            runtime.block_on(fleet_connection::import_devices())
        })();
        handle.update(move |state, _| {
            if state.fleet.import_generation != generation || !state.fleet.import_dialog_open {
                return;
            }
            state.fleet.import_loading = false;
            match result {
                Ok(devices) => state.fleet.import_devices = devices,
                Err(error) => state.fleet.import_error = error,
            }
        });
    });
}

pub(crate) fn start_manual_add(state: &mut State) {
    state.fleet.error.clear();
    state.fleet.connect_dialog_open = true;
}

fn qr_pixels(uri: &str) -> Result<Pixels, String> {
    let qr = QrCode::encode_text(uri, QrCodeEcc::Medium)
        .map_err(|_| "Could not render the authenticator QR code.".to_owned())?;
    let modules = u32::try_from(qr.size()).map_err(|_| "Invalid QR code size.".to_owned())?;
    let side = (modules + 8) * 5;
    let mut rgba = vec![255_u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let module_x = i32::try_from(x / 5).unwrap_or_default() - 4;
            let module_y = i32::try_from(y / 5).unwrap_or_default() - 4;
            if qr.get_module(module_x, module_y) {
                let start = ((y * side + x) * 4) as usize;
                rgba[start..start + 3].fill(0);
            }
        }
    }
    let pixels = Pixels::new();
    pixels.set(side, side, rgba);
    Ok(pixels)
}

fn start_qr(state: &mut State) {
    if state.fleet.qr_loading {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.fleet.qr_error = "Desktop is not ready.".to_owned();
        return;
    };
    state.fleet.qr_dialog_open = true;
    state.fleet.qr_loading = true;
    state.fleet.qr_error.clear();
    state.fleet.qr_pixels = None;
    state.fleet.pairing = None;
    state.fleet.pairing_error.clear();
    state.fleet.pairing_confirm = None;
    state.fleet.qr_generation = state.fleet.qr_generation.wrapping_add(1);
    let generation = state.fleet.qr_generation;
    std::thread::spawn(move || {
        let (result, pairing, serve) = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => {
                let result = runtime
                    .block_on(fleet_connection::provisioning_uri())
                    .and_then(|uri| qr_pixels(&uri));
                let pairing = runtime.block_on(fleet_connection::pairing_admin(
                    FleetPairingAdminAction::Status,
                    "",
                ));
                let serve = if result.is_ok() {
                    runtime.block_on(fleet_connection::ensure_local_serve())
                } else {
                    Ok(())
                };
                (result, pairing, serve)
            }
            Err(_) => {
                let error = "Could not initialize the local connection.".to_owned();
                (Err(error.clone()), Err(error), Ok(()))
            }
        };
        handle.update(move |state, _| {
            if state.fleet.qr_generation != generation {
                return;
            }
            state.fleet.qr_loading = false;
            match result {
                Ok(pixels) => state.fleet.qr_pixels = Some(pixels),
                Err(error) => state.fleet.qr_error = error,
            }
            if let Err(error) = serve {
                state.fleet.qr_error = error;
            }
            match pairing {
                Ok(status) => state.fleet.pairing = Some(status),
                Err(error) => state.fleet.pairing_error = error,
            }
        });
    });
}

/// Local operator pairing controls. Rotation also reloads the QR code because
/// earlier authenticator entries stop producing valid codes.
fn start_pairing_action(state: &mut State, action: FleetPairingAdminAction) {
    if state.fleet.pairing_busy {
        return;
    }
    let Some(handle) = AUTH_HANDLE.get().cloned() else {
        state.fleet.pairing_error = "Desktop is not ready.".to_owned();
        return;
    };
    state.fleet.pairing_busy = true;
    state.fleet.pairing_confirm = None;
    state.fleet.pairing_error.clear();
    let generation = state.fleet.qr_generation;
    std::thread::spawn(move || {
        let (status, pixels) = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => {
                let status = runtime.block_on(fleet_connection::pairing_admin(action, ""));
                let pixels = (status.is_ok() && action == FleetPairingAdminAction::RotateSecret)
                    .then(|| {
                        runtime
                            .block_on(fleet_connection::provisioning_uri())
                            .and_then(|uri| qr_pixels(&uri))
                    });
                (status, pixels)
            }
            Err(_) => (
                Err("Could not initialize the local connection.".to_owned()),
                None,
            ),
        };
        handle.update(move |state, _| {
            if state.fleet.qr_generation != generation {
                return;
            }
            state.fleet.pairing_busy = false;
            match status {
                Ok(status) => state.fleet.pairing = Some(status),
                Err(error) => state.fleet.pairing_error = error,
            }
            match pixels {
                Some(Ok(pixels)) => {
                    state.fleet.qr_pixels = Some(pixels);
                    state.fleet.qr_error.clear();
                }
                Some(Err(error)) => {
                    state.fleet.qr_pixels = None;
                    state.fleet.qr_error = error;
                }
                None => {}
            }
        });
    });
}

fn pairing_summary(status: &FleetPairingStatus) -> String {
    if status.locked {
        "Locked after repeated failed codes".to_owned()
    } else if status.consecutive_failures > 0 {
        format!(
            "Ready ({} of {} failed codes before lockout)",
            status.consecutive_failures, status.failure_limit
        )
    } else {
        "Ready".to_owned()
    }
}

fn pairing_controls(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let status = state.fleet.pairing.as_ref()?;
    let note = |value: &'static str| {
        text(value)
            .font(ui_font(13.0, 400.0))
            .color(theme.color("#969696"))
            .wrap()
    };
    let mut controls = col()
        .w_full()
        .gap(8.0)
        .child(stat_row("Pairing", pairing_summary(status), theme))
        .child(stat_row(
            "Paired Clients",
            status.tokens.len().to_string(),
            theme,
        ));
    if state.fleet.pairing_busy {
        return Some(controls.child(note("Updating pairing…")));
    }
    let mut buttons = row().w_full().gaps(8.0, 8.0);
    match state.fleet.pairing_confirm {
        Some(FleetPairingAdminAction::RotateSecret) => {
            controls = controls.child(note(
                "A new secret replaces this QR code. Existing authenticator entries stop working; paired clients stay connected.",
            ));
            buttons = buttons
                .child(
                    form_button("Confirm New Secret", theme)
                        .key("fleet-pairing-rotate-confirm")
                        .on_press(|s: &mut State| {
                            start_pairing_action(s, FleetPairingAdminAction::RotateSecret)
                        }),
                )
                .child(
                    form_button("Cancel", theme)
                        .key("fleet-pairing-cancel")
                        .on_press(|s: &mut State| s.fleet.pairing_confirm = None),
                );
        }
        Some(FleetPairingAdminAction::RevokeAll) => {
            controls = controls.child(note(
                "Every paired client and registered host loses access to this app server and must pair again.",
            ));
            buttons = buttons
                .child(
                    form_button("Confirm Revoke", theme)
                        .key("fleet-pairing-revoke-confirm")
                        .on_press(|s: &mut State| {
                            start_pairing_action(s, FleetPairingAdminAction::RevokeAll)
                        }),
                )
                .child(
                    form_button("Cancel", theme)
                        .key("fleet-pairing-cancel")
                        .on_press(|s: &mut State| s.fleet.pairing_confirm = None),
                );
        }
        _ => {
            if status.locked {
                buttons = buttons.child(
                    form_button("Re-arm Pairing", theme)
                        .key("fleet-pairing-rearm")
                        .on_press(|s: &mut State| {
                            start_pairing_action(s, FleetPairingAdminAction::Rearm)
                        }),
                );
            }
            buttons = buttons.child(
                form_button("New Secret", theme)
                    .key("fleet-pairing-rotate")
                    .on_press(|s: &mut State| {
                        s.fleet.pairing_confirm = Some(FleetPairingAdminAction::RotateSecret)
                    }),
            );
            if !status.tokens.is_empty() {
                buttons = buttons.child(
                    form_button("Revoke Paired Clients", theme)
                        .key("fleet-pairing-revoke")
                        .on_press(|s: &mut State| {
                            s.fleet.pairing_confirm = Some(FleetPairingAdminAction::RevokeAll)
                        }),
                );
            }
        }
    }
    Some(controls.child(buttons))
}
fn tab_button(
    tab: FleetTab,
    section: FleetSection,
    active: bool,
    compact: bool,
    theme: ThemeStyle<'_>,
) -> El {
    let glyph = match (tab, section) {
        (FleetTab::All, _) => section.glyph(),
        (FleetTab::Available, FleetSection::VirtualMachines) => &FLEET_VIRTUAL_MACHINE,
        (FleetTab::Enabled, FleetSection::VirtualMachines) => &crate::icons::PACKAGE,
        (FleetTab::Available, FleetSection::AppServers) => &PLUS,
        (FleetTab::Enabled, FleetSection::AppServers) => &crate::icons::CHECK,
        (FleetTab::Available, FleetSection::ResearchTools) => &FLEET,
        (FleetTab::Enabled, FleetSection::ResearchTools) => &FLEET_VIRTUAL_MACHINE,
    };
    let label = tab.label(section);
    let button = if compact {
        crate::design::segmented_icon_tab(label, glyph, active, theme)
    } else {
        crate::design::segmented_tab(label, Some(glyph), active, true, theme)
    };
    button.key(tab.key()).on_press(move |state: &mut State| {
        state.navigate_to(ViewLocation::Fleet(section, tab));
    })
}

fn stat_row(label: &'static str, value: String, theme: ThemeStyle<'_>) -> El {
    row()
        .w_full()
        .h(32.0)
        .center_y()
        .child(
            text(label)
                .grow(1.0)
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696")),
        )
        .child(
            text(value)
                .font(ui_font(13.0, 500.0))
                .color(theme.color("#f2f2f2")),
        )
}

fn stat_block(
    rows: impl IntoIterator<Item = El>,
    top_spacing: f32,
    top_divider: bool,
    theme: ThemeStyle<'_>,
) -> El {
    let divider = || el().w_full().h(1.0).fill(theme.color("#303030"));
    let mut block = col().w_full().mt(top_spacing);
    if top_divider {
        block = block.child(divider());
    }
    for row in rows {
        block = block.child(row);
    }
    block.child(divider())
}

fn server_name(server: &FleetServer) -> &str {
    if server.display_name.is_empty() {
        &server.host_name
    } else {
        &server.display_name
    }
}

fn resource_size(bytes: u64) -> String {
    const MIB: f64 = 1_048_576.0;
    const GIB: f64 = 1_073_741_824.0;
    const TIB: u64 = 1_099_511_627_776;
    if bytes >= TIB {
        format!("{:.1} TiB", bytes as f64 / TIB as f64)
    } else if bytes >= GIB as u64 {
        format!("{:.1} GiB", bytes as f64 / GIB)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB)
    }
}

fn resource_values(server: &FleetServer, detailed: bool) -> [String; 3] {
    let Some(resources) = &server.resources else {
        return std::array::from_fn(|_| "Unavailable".to_owned());
    };
    let cpu = if resources.cpu_logical_cores == 0 {
        "Unavailable".to_owned()
    } else {
        format!("{} logical cores", resources.cpu_logical_cores)
    };
    let size = |total, available| {
        if total == 0 {
            "Unavailable".to_owned()
        } else if detailed {
            format!(
                "{} available / {} total",
                resource_size(available),
                resource_size(total)
            )
        } else {
            resource_size(total)
        }
    };
    [
        cpu,
        size(
            resources.memory_total_bytes,
            resources.memory_available_bytes,
        ),
        size(resources.disk_total_bytes, resources.disk_available_bytes),
    ]
}

fn server_mark(server: &FleetServer, theme: ThemeStyle<'_>) -> El {
    let (glyph, foreground, size) = match server.os_vendor.as_str() {
        "Apple" => (&FLEET_APPLE, "#f2f2f2", 28.0),
        "Microsoft" => (&FLEET_WINDOWS, "#0078d4", 28.0),
        "Linux" => (&FLEET_LINUX, "#f2f2f2", 30.0),
        _ => (&FLEET, "#bdbdbd", 25.0),
    };
    el().size(40.0, 40.0)
        .center()
        .child(icon(glyph, size).color(theme.color(foreground)))
}

/// Card mark (40) plus its gap (10) beside a card title.
const CARD_MARK_WIDTH: f32 = 50.0;

fn fleet_columns(page_width: f32) -> usize {
    ((page_width + 16.0) / (220.0 + 16.0))
        .floor()
        .clamp(1.0, 4.0) as usize
}

fn server_card(server: &FleetServer, state: &State, text_width: f32, theme: ThemeStyle<'_>) -> El {
    let is_local = server.id == "local";
    let available = !state.fleet.busy && !is_local;
    let id = server.id.clone();
    let enabled = server.enabled;
    let display_name = server.display_name.clone();
    let [cpu, memory, disk] = resource_values(server, false);
    let toggle = if is_local {
        text("Local")
            .font(ui_font(13.0, 450.0))
            .color(theme.color("#969696"))
    } else {
        let mut toggle = toggle_button(
            format!("fleet-server-toggle-{id}"),
            format!("{} connection", server_name(server)),
            enabled,
            available,
            theme,
        );
        if available {
            toggle = toggle.on_press(move |state: &mut State| {
                start_mutation(
                    state,
                    Mutation::Update {
                        id: id.clone(),
                        enabled: !enabled,
                        display_name: display_name.clone(),
                    },
                );
            });
        }
        toggle
    };
    let details_id = server.id.clone();
    col()
        .key(format!("fleet-server-card-{}", server.id))
        .w_full()
        .min_w(0.0)
        .min_h(214.0)
        .px(12.0)
        .pt(16.0)
        .pb(14.0)
        .radius(crate::design::CARD_RADIUS)
        .continuous_corners()
        .fill(theme.color("#191919"))
        .border(1.0, theme.color("#2a2a2a"))
        .child(
            row()
                .w_full()
                .h(40.0)
                .gap(10.0)
                .center_y()
                .child(server_mark(server, theme))
                .child(
                    crate::design::faded_lines(
                        server_name(server).to_owned(),
                        ui_font(16.0, 600.0),
                        theme.color("#f2f2f2"),
                        2,
                        text_width - CARD_MARK_WIDTH,
                    )
                    .grow(1.0)
                    .min_w(0.0),
                ),
        )
        .child(stat_block(
            [
                stat_row("OS", server.os_name.clone(), theme),
                stat_row(
                    "Contract",
                    format!("v{}.{}", server.protocol_major, server.protocol_minor),
                    theme,
                ),
                stat_row("Condition", server.condition.clone(), theme),
            ],
            12.0,
            true,
            theme,
        ))
        .child(stat_block(
            [
                stat_row("CPU", cpu, theme),
                stat_row("Memory", memory, theme),
                stat_row("Disk", disk, theme),
            ],
            2.0,
            false,
            theme,
        ))
        .child(
            row()
                .w_full()
                .pt(12.0)
                .center_y()
                .child(toggle)
                .child(el().grow(1.0))
                .child(if is_local {
                    el().key("fleet-local-qr")
                        .role("button")
                        .label("Show authenticator QR code")
                        .help("Show authenticator QR code")
                        .size(26.0, 26.0)
                        .center()
                        .radius(8.0)
                        .continuous_corners()
                        .hover(theme.color("#303030"))
                        .on_press(start_qr)
                        .child(icon(&FLEET_QR, 17.0).color(theme.color("#bdbdbd")))
                } else {
                    el().size(0.0, 0.0)
                })
                .child(
                    el().key(format!("fleet-server-details-{}", server.id))
                        .role("button")
                        .label(format!("View {} app-server details", server_name(server)))
                        .help("View app-server details")
                        .size(26.0, 26.0)
                        .mr(-5.0)
                        .center()
                        .radius(8.0)
                        .continuous_corners()
                        .hover(theme.color("#303030"))
                        .on_press(move |state: &mut State| {
                            if let Some(server) = state
                                .fleet
                                .servers
                                .iter()
                                .find(|server| server.id == details_id)
                                .or_else(|| (details_id == "local").then_some(&state.fleet.local))
                            {
                                state.fleet.details_name_edit = TextEdit::new(&server.display_name);
                                state.fleet.details_id = Some(details_id.clone());
                                state.fleet.remove_confirm = false;
                            }
                        })
                        .child(icon(&INFO, 17.0).color(theme.color("#bdbdbd"))),
                ),
        )
}

fn vm_run_button(
    index: usize,
    item: &VirtualMachineItem,
    state: &State,
    theme: ThemeStyle<'_>,
) -> El {
    let active = item.machine.can_run;
    let mut button = el()
        .key(format!("fleet-vm-run-{index}"))
        .role("button")
        .label(format!(
            "{} Can Run allowance: {}",
            item.machine.name,
            if active { "On" } else { "Off" }
        ))
        .help(format!("Can Run: {}", if active { "On" } else { "Off" }))
        .size(26.0, 26.0)
        .center()
        .radius(8.0)
        .continuous_corners()
        .hover(theme.color("#303030"))
        .child(
            icon(if active { &VM_RUN_FILLED } else { &VM_RUN }, 17.0)
                .color(theme.color(if active { "#f2f2f2" } else { "#bdbdbd" })),
        );
    if !state.fleet.vm_busy {
        let mut action = virtual_machine_mutation(item);
        action.can_run = !active;
        button = button.on_press(move |state: &mut State| {
            start_virtual_machine_mutation(state, action.clone());
        });
    }
    button
}

fn virtual_machine_card(
    index: usize,
    item: &VirtualMachineItem,
    state: &State,
    text_width: f32,
    theme: ThemeStyle<'_>,
) -> El {
    let enabled = item.machine.enabled;
    let mut toggle = toggle_button(
        format!("fleet-vm-toggle-{index}"),
        format!("{} virtual machine", item.machine.name),
        enabled,
        !state.fleet.vm_busy,
        theme,
    );
    if !state.fleet.vm_busy {
        let mut action = virtual_machine_mutation(item);
        action.enabled = !enabled;
        toggle = toggle.on_press(move |state: &mut State| {
            start_virtual_machine_mutation(state, action.clone());
        });
    }
    let footer = row()
        .w_full()
        .pt(12.0)
        .center_y()
        .child(toggle)
        .child(if enabled {
            let menu = SelectionMenu::VirtualMachineWorkspaces { index };
            workspace_scope_button(
                workspace_scope_label(
                    state,
                    item.machine.all_workspaces,
                    &item.machine.workspace_ids,
                ),
                state.selection_menu == Some(menu),
                move |state| crate::toggle_selection_menu(state, menu),
                theme,
            )
            .key(format!("fleet-vm-scope-{index}"))
            .ml(5.0)
            .min_w(0.0)
            .max_w(140.0)
        } else {
            el().size(0.0, 0.0)
        })
        .child(el().grow(1.0))
        .child(vm_run_button(index, item, state, theme).mr(-5.0));
    col()
        .key(format!(
            "fleet-vm-card-{}-{}",
            item.host_id, item.machine.id
        ))
        .w_full()
        .min_w(0.0)
        .min_h(170.0)
        .px(12.0)
        .pt(16.0)
        .pb(14.0)
        .radius(crate::design::CARD_RADIUS)
        .continuous_corners()
        .fill(theme.color("#191919"))
        .border(1.0, theme.color("#2a2a2a"))
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    el().size(40.0, 40.0)
                        .center()
                        .child(
                            icon(
                                if item.machine.provider == "Tart" {
                                    &FLEET_VIRTUAL_MACHINE
                                } else {
                                    &FLEET_WINDOWS
                                },
                                28.0,
                            )
                            .color(theme.color(
                                if item.machine.provider == "Tart" {
                                    "#c8c8c8"
                                } else {
                                    "#0078d4"
                                },
                            )),
                        )
                        .child(
                            el().key(format!("fleet-vm-badge-{index}"))
                                .absolute(18.0, 27.0)
                                .size(22.0, 13.0)
                                .center()
                                .radius(6.5)
                                .continuous_corners()
                                .fill(theme.color("#242424"))
                                .fill(theme.color("#191919"))
                                .border(1.0, theme.color("#2a2a2a"))
                                .child(
                                    text("VM")
                                        .font(ui_font(9.0, 650.0))
                                        .color(theme.color("#f2f2f2")),
                                ),
                        ),
                )
                .child(
                    crate::design::faded_lines(
                        item.machine.name.clone(),
                        ui_font(16.0, 600.0),
                        theme.color("#f2f2f2"),
                        2,
                        text_width - CARD_MARK_WIDTH,
                    )
                    .grow(1.0)
                    .min_w(0.0),
                ),
        )
        .child(stat_block(
            [
                stat_row("Host", item.host_name.clone(), theme),
                stat_row("Status", item.machine.state.clone(), theme),
                stat_row("Source", item.machine.provider.clone(), theme),
                stat_row(
                    "Generation",
                    if item.machine.provider == "Tart" {
                        "—".to_owned()
                    } else {
                        item.machine.generation.to_string()
                    },
                    theme,
                ),
                stat_row(
                    "Auto-Scaling",
                    if item.machine.allow_auto_scaling {
                        "On"
                    } else {
                        "Off"
                    }
                    .to_owned(),
                    theme,
                ),
            ],
            12.0,
            true,
            theme,
        ))
        .child(footer)
}

fn close_add_compute_resource(state: &mut State) {
    if !state.swarm_controls.busy && !state.fleet.vm_busy {
        state.fleet.add_resource_dialog_open = false;
        state.fleet.resource_type_open = false;
        state.fleet.usage_menu_open = false;
        state.fleet.vm_menu_open = false;
        state.swarm_controls.container_host_menu_open = false;
        state.fleet.guest_password.clear();
    }
}

fn unregistered_machines(state: &State) -> Vec<&VirtualMachineItem> {
    let provider = match state.fleet.resource_type {
        ComputeResourceType::HyperV => "Hyper-V",
        ComputeResourceType::Tart => "Tart",
        _ => return Vec::new(),
    };
    state
        .fleet
        .virtual_machines
        .iter()
        .filter(|item| item.machine.provider == provider && !item.machine.registered)
        .collect()
}

fn vm_selector_width(label: &str) -> f32 {
    (rune::text::measure(label, &[], ui_font(14.0, 400.0), None).0 + 48.0)
        .ceil()
        .clamp(180.0, 260.0)
}

fn add_selected_virtual_machine(state: &mut State) {
    let Some((host_id, vm_id)) = state.fleet.selected_vm.as_ref() else {
        return;
    };
    let Some(item) = state
        .fleet
        .virtual_machines
        .iter()
        .find(|item| item.host_id == *host_id && item.machine.id == *vm_id)
    else {
        state.fleet.vm_error = "Selected virtual machine is no longer available.".into();
        return;
    };
    let mut action = virtual_machine_mutation(item);
    action.used_for_discovery = state.fleet.resource_usage.discovery;
    action.used_for_validation = state.fleet.resource_usage.validation;
    action.allow_auto_scaling = state.fleet.allow_auto_scaling;
    action.guest_username = state.fleet.guest_username.text.clone();
    action.guest_password = state.fleet.guest_password.text.clone();
    start_virtual_machine_mutation(state, action);
    state.fleet.guest_password.clear();
    if state.fleet.vm_busy {
        state.fleet.add_resource_dialog_open = false;
    }
}

pub(crate) fn add_compute_resource_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let selected_type = state.fleet.resource_type;
    let mut type_selector = row()
        .key("fleet-compute-type-select")
        .role("button")
        .label(format!("Compute Type: {}", selected_type.label()))
        .w(selected_type.selector_width())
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
            icon(
                match selected_type {
                    ComputeResourceType::Docker => &crate::icons::DOCKER,
                    ComputeResourceType::Podman => &crate::icons::PACKAGE,
                    ComputeResourceType::HyperV | ComputeResourceType::Tart => {
                        &FLEET_VIRTUAL_MACHINE
                    }
                },
                16.0,
            )
            .color(theme.color("#c8c8c8")),
        )
        .child(
            text(selected_type.label())
                .grow(1.0)
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#e2e2e2")),
        )
        .child(
            icon(
                if state.fleet.resource_type_open {
                    &CHEVRON_UP
                } else {
                    &CHEVRON_DOWN
                },
                13.0,
            )
            .color(theme.color("#b8b8b8")),
        );
    if state.swarm_controls.container_edit_locked {
        type_selector = type_selector.focusable(false).opacity(0.5);
    } else {
        type_selector = type_selector.on_press(|state: &mut State| {
            state.swarm_controls.container_host_menu_open = false;
            state.fleet.vm_menu_open = false;
            state.fleet.usage_menu_open = false;
            state.fleet.resource_type_open = !state.fleet.resource_type_open;
        });
    }
    let usage = state.fleet.resource_usage;
    let usage_label = match (usage.discovery, usage.validation) {
        (true, true) => "Discovery, Validation",
        (true, false) => "Discovery",
        (false, true) => "Validation",
        (false, false) => "Choose uses",
    };
    let mut usage_selector = row()
        .key("fleet-compute-used-for-select")
        .role("button")
        .label(format!("Used For: {usage_label}"))
        .w(
            (rune::text::measure(usage_label, &[], ui_font(14.0, 400.0), None).0 + 48.0)
                .ceil()
                .clamp(120.0, 240.0),
        )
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
            text(usage_label)
                .grow(1.0)
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#e2e2e2")),
        )
        .child(
            icon(
                if state.fleet.usage_menu_open {
                    &CHEVRON_UP
                } else {
                    &CHEVRON_DOWN
                },
                13.0,
            )
            .color(theme.color("#b8b8b8")),
        );
    if state.swarm_controls.container_edit_locked || state.fleet.vm_busy {
        usage_selector = usage_selector.focusable(false).opacity(0.5);
    } else {
        usage_selector = usage_selector.on_press(|state: &mut State| {
            state.fleet.resource_type_open = false;
            state.fleet.vm_menu_open = false;
            state.swarm_controls.container_host_menu_open = false;
            state.fleet.usage_menu_open = !state.fleet.usage_menu_open;
        });
    }
    let mut rows = vec![
        crate::workspace_creation::row_with_control(
            "Compute Type",
            "Select how the resource runs.",
            type_selector,
            theme,
        ),
        crate::workspace_creation::row_with_control(
            "Used For",
            "Choose Discovery, Validation, or both.",
            usage_selector,
            theme,
        ),
    ];
    let scaling_description = match selected_type {
        ComputeResourceType::Docker => {
            "Start more containers from this Docker image when work needs them."
        }
        ComputeResourceType::Podman => {
            "Start more containers from this Podman image when work needs them."
        }
        ComputeResourceType::HyperV => {
            "Clone this VM with Export-VM and Import-VM as needed. This may use significant time, storage, and memory."
        }
        ComputeResourceType::Tart => "Clone this Tart VM when work needs another instance.",
    };
    let scaling_checked = state.fleet.allow_auto_scaling;
    let mut scaling_control = row()
        .key("fleet-compute-auto-scaling")
        .role("checkbox")
        .checked(scaling_checked)
        .label("Allow Auto-Scaling")
        .size(22.0, 22.0)
        .center()
        .radius(5.0)
        .border(
            1.0,
            theme.color(if scaling_checked {
                "#c8c8c8"
            } else {
                "#555555"
            }),
        )
        .fill(theme.color(if scaling_checked {
            "#353535"
        } else {
            "#282828"
        }))
        .hover(theme.color("#414141"))
        .child(if scaling_checked {
            icon(&crate::icons::CHECK, 15.0).color(theme.color("#e2e2e2"))
        } else {
            el()
        });
    if state.swarm_controls.container_edit_locked || state.fleet.vm_busy {
        scaling_control = scaling_control.focusable(false).opacity(0.5);
    } else {
        scaling_control = scaling_control.on_press(|state: &mut State| {
            state.fleet.allow_auto_scaling = !state.fleet.allow_auto_scaling;
        });
    }
    rows.push(crate::workspace_creation::row_with_control(
        "Allow Auto-Scaling",
        scaling_description,
        scaling_control,
        theme,
    ));
    match selected_type {
        ComputeResourceType::Docker => {
            let mut fields = crate::swarm_controls::container_fields(state, false, theme);
            rows.insert(1, fields.remove(0));
            rows.extend(fields);
        }
        ComputeResourceType::Podman => {
            let mut fields = crate::swarm_controls::container_fields(state, true, theme);
            rows.insert(1, fields.remove(0));
            rows.extend(fields);
        }
        ComputeResourceType::HyperV | ComputeResourceType::Tart => {
            if selected_type == ComputeResourceType::HyperV && state.fleet.allow_auto_scaling {
                rows.push(crate::workspace_creation::row_with_control(
                    "Guest Username",
                    "Windows guest account used by PowerShell Direct for cloned VMs.",
                    crate::workspace_creation::field(
                        &state.fleet.guest_username,
                        "fleet-compute-guest-username",
                        "Guest username",
                        theme,
                        |state| &mut state.fleet.guest_username,
                    ),
                    theme,
                ));
                rows.push(crate::workspace_creation::row_with_control(
                    "Guest Password",
                    "Stored on the app server and used only for cloned VM commands.",
                    text_input(&state.fleet.guest_password, ui_font(14.0, 400.0))
                        .key("fleet-compute-guest-password")
                        .secure()
                        .single_line()
                        .w(180.0)
                        .h(32.0)
                        .px(10.0)
                        .radius(8.0)
                        .fill(theme.color("#282828"))
                        .color(theme.color("#e2e2e2"))
                        .on_edit(|state: &mut State| &mut state.fleet.guest_password),
                    theme,
                ));
            }
            let choices = unregistered_machines(state);
            let label = if let Some(item) = choices.iter().find(|item| {
                state.fleet.selected_vm.as_ref()
                    == Some(&(item.host_id.clone(), item.machine.id.clone()))
            }) {
                format!("{} · {}", item.machine.name, item.host_name)
            } else if choices.is_empty() {
                if state.fleet.vm_loading {
                    "Finding virtual machines…".to_owned()
                } else {
                    "No virtual machines available".to_owned()
                }
            } else {
                "Select virtual machine".to_owned()
            };
            let mut selection = row()
                .key("fleet-compute-vm-select")
                .role("button")
                .label(format!("Virtual Machine: {label}"))
                .w(vm_selector_width(&label))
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
                    text(label)
                        .grow(1.0)
                        .min_w(0.0)
                        .fade_truncate()
                        .font(ui_font(14.0, 400.0))
                        .color(theme.color("#e2e2e2")),
                )
                .child(
                    icon(
                        if state.fleet.vm_menu_open {
                            &CHEVRON_UP
                        } else {
                            &CHEVRON_DOWN
                        },
                        13.0,
                    )
                    .color(theme.color("#b8b8b8")),
                );
            if choices.is_empty() || state.fleet.vm_busy {
                selection = selection.focusable(false).opacity(0.5);
            } else {
                selection = selection.on_press(|state: &mut State| {
                    state.fleet.resource_type_open = false;
                    state.fleet.vm_menu_open = !state.fleet.vm_menu_open;
                });
            }
            rows.push(crate::workspace_creation::row_with_control(
                "Virtual Machine",
                "Choose a discovered virtual machine. Run access stays off until enabled on its resource card.",
                selection,
                theme,
            ));
            if !state.fleet.vm_error.is_empty() {
                rows.push(text(state.fleet.vm_error.clone()).color(theme.color("#e07676")));
            }
        }
    }
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(crate::settings_form_card(rows, theme));
    if matches!(
        selected_type,
        ComputeResourceType::Docker | ComputeResourceType::Podman
    ) && !state.swarm_controls.error.is_empty()
    {
        body = body.child(text(state.swarm_controls.error.clone()).color(theme.color("#e07676")));
    }
    if matches!(
        selected_type,
        ComputeResourceType::Docker | ComputeResourceType::Podman
    ) && state.swarm_controls.busy
    {
        body = body.child(text("Saving on selected app servers…").color(theme.color("#969696")));
    }
    let mut actions = row().w_full().gap(8.0).child(el().grow(1.0)).child(
        form_button("Cancel", theme)
            .key("fleet-compute-cancel")
            .on_press(close_add_compute_resource),
    );
    if !state.swarm_controls.busy && !state.fleet.vm_busy {
        actions = match selected_type {
            ComputeResourceType::Docker => actions.child(
                form_button(
                    if state.swarm_controls.container_edit_locked {
                        "Retry Registration"
                    } else {
                        "Add Compute Resource"
                    },
                    theme,
                )
                .key("fleet-compute-save")
                .on_press(crate::swarm_controls::save_docker_container),
            ),
            ComputeResourceType::Podman => actions.child(
                form_button(
                    if state.swarm_controls.container_edit_locked {
                        "Retry Registration"
                    } else {
                        "Add Compute Resource"
                    },
                    theme,
                )
                .key("fleet-compute-save")
                .on_press(crate::swarm_controls::save_podman_container),
            ),
            ComputeResourceType::HyperV | ComputeResourceType::Tart
                if unregistered_machines(state).iter().any(|item| {
                    state.fleet.selected_vm.as_ref()
                        == Some(&(item.host_id.clone(), item.machine.id.clone()))
                }) =>
            {
                actions.child(
                    form_button("Add Compute Resource", theme)
                        .key("fleet-compute-save")
                        .on_press(add_selected_virtual_machine),
                )
            }
            _ => actions,
        };
    }
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "fleet-add-compute-dialog",
            title: "Add Compute Resource",
            width: 640.0,
            focus_return: "fleet-add-compute-resource",
        },
        body,
        actions,
        theme,
        close_add_compute_resource,
    )
}

pub(crate) fn compute_type_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    let selected_type = state.fleet.resource_type;
    crate::in_place_menu::panel(
        "fleet-compute-type-select".to_owned(),
        crate::in_place_menu::MenuSpec {
            title: "Compute Type",
            width: selected_type.menu_width(),
            item_help: None,
        },
        ComputeResourceType::ALL
            .iter()
            .position(|kind| *kind == selected_type)
            .unwrap_or(0),
        ComputeResourceType::ALL
            .into_iter()
            .map(|kind| crate::in_place_menu::MenuItem {
                value: kind.label().to_owned(),
                label: kind.label().to_owned(),
                detail: None,
                selected: kind == selected_type,
            })
            .collect(),
        theme,
        (
            |_state: &mut State, _index| {},
            |state: &mut State, value, _tx| {
                if let Some(kind) = ComputeResourceType::ALL
                    .into_iter()
                    .find(|kind| kind.label() == value)
                {
                    state.fleet.resource_type = kind;
                    state.fleet.allow_auto_scaling = false;
                    state.fleet.guest_username.clear();
                    state.fleet.guest_password.clear();
                    state.fleet.selected_vm = None;
                    state.fleet.resource_type_open = false;
                    state.fleet.usage_menu_open = false;
                    state.fleet.vm_menu_open = false;
                    if matches!(
                        kind,
                        ComputeResourceType::Docker | ComputeResourceType::Podman
                    ) {
                        crate::swarm_controls::select_container_engine(
                            state,
                            kind == ComputeResourceType::Podman,
                        );
                    } else {
                        state.swarm_controls.container_host_menu_open = false;
                    }
                }
            },
        ),
    )
    .modal(true, |state: &mut State| {
        state.fleet.resource_type_open = false
    })
}

pub(crate) fn compute_usage_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    let usage = state.fleet.resource_usage;
    crate::in_place_menu::panel(
        "fleet-compute-used-for-select".to_owned(),
        crate::in_place_menu::MenuSpec {
            title: "Used For",
            width: 180.0,
            item_help: None,
        },
        0,
        [
            ("discovery", "Discovery", usage.discovery),
            ("validation", "Validation", usage.validation),
        ]
        .into_iter()
        .map(|(value, label, selected)| crate::in_place_menu::MenuItem {
            value: value.to_owned(),
            label: label.to_owned(),
            detail: None,
            selected,
        })
        .collect(),
        theme,
        (
            |_state: &mut State, _index| {},
            |state: &mut State, value, _tx| {
                let usage = &mut state.fleet.resource_usage;
                match value.as_str() {
                    "discovery" if !usage.discovery || usage.validation => {
                        usage.discovery = !usage.discovery;
                    }
                    "validation" if !usage.validation || usage.discovery => {
                        usage.validation = !usage.validation;
                    }
                    _ => {}
                }
            },
        ),
    )
    .modal(true, |state: &mut State| {
        state.fleet.usage_menu_open = false
    })
}

pub(crate) fn virtual_machine_menu(state: &State, theme: ThemeStyle<'_>) -> El {
    let choices = unregistered_machines(state);
    let active = choices
        .iter()
        .position(|item| {
            state.fleet.selected_vm.as_ref()
                == Some(&(item.host_id.clone(), item.machine.id.clone()))
        })
        .unwrap_or(0);
    crate::in_place_menu::panel(
        "fleet-compute-vm-select".to_owned(),
        crate::in_place_menu::MenuSpec {
            title: "Virtual Machine",
            width: 300.0,
            item_help: None,
        },
        active,
        choices
            .into_iter()
            .map(|item| crate::in_place_menu::MenuItem {
                value: serde_json::to_string(&(&item.host_id, &item.machine.id))
                    .expect("virtual machine IDs serialize"),
                label: item.machine.name.clone(),
                detail: Some(item.host_name.clone()),
                selected: state.fleet.selected_vm.as_ref()
                    == Some(&(item.host_id.clone(), item.machine.id.clone())),
            })
            .collect(),
        theme,
        (
            |_state: &mut State, _index| {},
            |state: &mut State, value, _tx| {
                if let Ok((host_id, vm_id)) = serde_json::from_str::<(String, String)>(&value)
                    && unregistered_machines(state)
                        .iter()
                        .any(|item| item.host_id == host_id && item.machine.id == vm_id)
                {
                    state.fleet.selected_vm = Some((host_id, vm_id));
                    state.fleet.vm_error.clear();
                }
                state.fleet.vm_menu_open = false;
            },
        ),
    )
    .modal(true, |state: &mut State| state.fleet.vm_menu_open = false)
}

pub(crate) fn render(state: &State, theme: ThemeStyle<'_>, page_width: f32) -> Vec<El> {
    let section = state.fleet_section;
    let tab_widths =
        FleetTab::ALL.map(|tab| crate::design::segmented_tab_width(tab.label(section), true));
    let labeled_width = crate::design::segmented_group_width(&tab_widths);
    let add_width = match section {
        FleetSection::AppServers => crate::design::segmented_tab_width("Add App Server", true),
        FleetSection::VirtualMachines => {
            crate::design::segmented_tab_width("Add Compute Resource", true)
        }
        FleetSection::ResearchTools => 0.0,
    };
    let add_gap = if add_width > 0.0 { 12.0 } else { 0.0 };
    let compact = page_width
        < crate::titled_view_tabs_width(section.label(), labeled_width) + add_gap + add_width;
    let displayed_width = if compact {
        crate::design::segmented_group_width(&[crate::design::CONTROL_HEIGHT; 3])
    } else {
        labeled_width
    };
    let title_tabs_wrap =
        page_width < crate::titled_view_tabs_width(section.label(), displayed_width);
    let add_wraps = section != FleetSection::ResearchTools
        && page_width
            < crate::titled_view_tabs_width(
                section.label(),
                crate::design::segmented_group_width(&[crate::design::CONTROL_HEIGHT; 3]),
            ) + add_gap
                + add_width;
    let mut tabs = crate::design::segmented_control(theme)
        .key("fleet-view-tabs")
        .label("Hive views");
    for tab in FleetTab::ALL {
        tabs = tabs.child(tab_button(
            tab,
            section,
            state.fleet.tab == tab,
            compact,
            theme,
        ));
    }
    let title_tabs = if title_tabs_wrap {
        col()
            .gap(8.0)
            .child(crate::tab_view_title(section.label(), theme))
            .child(tabs)
    } else {
        crate::titled_view_tabs(section.label(), tabs, theme)
    };
    let mut header = row().w_full().center_y().gap(12.0).child(title_tabs);
    if section == FleetSection::AppServers {
        let add = crate::workspace_view::header_add_button(
            "fleet-add-server",
            "Add App Server",
            "Add an app server",
            add_width,
            theme,
            |state: &mut State| {
                crate::toggle_selection_menu(state, crate::SelectionMenu::FleetAdd);
            },
            true,
        );
        if add_wraps {
            header = col()
                .w_full()
                .gap(8.0)
                .child(header)
                .child(row().w_full().child(el().grow(1.0)).child(add));
        } else {
            header = header.child(add);
        }
    }
    if section == FleetSection::VirtualMachines {
        let add = crate::workspace_view::header_add_button(
            "fleet-add-compute-resource",
            "Add Compute Resource",
            "Add Compute Resource",
            add_width,
            theme,
            |s: &mut State| {
                s.fleet.add_resource_dialog_open = true;
                s.fleet.resource_type = ComputeResourceType::Docker;
                s.fleet.resource_type_open = false;
                s.fleet.resource_usage = ComputeUsage::default();
                s.fleet.allow_auto_scaling = false;
                s.fleet.guest_username.clear();
                s.fleet.guest_password.clear();
                s.fleet.usage_menu_open = false;
                s.fleet.vm_menu_open = false;
                s.fleet.selected_vm = None;
                crate::swarm_controls::begin_container_draft(s);
                crate::swarm_controls::refresh(s);
                start_virtual_machine_load(s);
            },
            true,
        );
        header = if add_wraps {
            col()
                .w_full()
                .gap(8.0)
                .child(header)
                .child(row().w_full().child(el().grow(1.0)).child(add))
        } else {
            header.child(add)
        };
    }
    let mut content = vec![header];
    if section == FleetSection::VirtualMachines {
        content.extend(crate::swarm_controls::fleet(state, theme));
    }
    if section == FleetSection::ResearchTools {
        content.extend(render_research_tools(state, theme));
        return content;
    }
    if !state.fleet.error.is_empty() {
        content.push(
            text(state.fleet.error.clone())
                .key("fleet-error")
                .mt(10.0)
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    if section == FleetSection::VirtualMachines && !state.fleet.vm_error.is_empty() {
        content.push(
            text(state.fleet.vm_error.clone())
                .key("fleet-vm-error")
                .mt(10.0)
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let mut cards = row()
        .key("fleet-cards")
        .w_full()
        .mt(6.0)
        .gaps(16.0, 16.0)
        .equal_columns(fleet_columns(page_width));
    let text_width =
        crate::design::grid_card_text_width(page_width, fleet_columns(page_width), 16.0, 12.0);
    let mut count = 0;
    if section == FleetSection::AppServers {
        if state.fleet.tab != FleetTab::Available {
            let mut local = state.fleet.local.clone();
            local.condition = if matches!(state.connection, ConnectionStatus::Connected { .. }) {
                "Online".to_owned()
            } else {
                "Offline".to_owned()
            };
            count += 1;
            cards = cards.child(server_card(&local, state, text_width, theme));
        }
        for server in state
            .fleet
            .servers
            .iter()
            .filter(|server| match state.fleet.tab {
                FleetTab::All => true,
                FleetTab::Available => !server.enabled,
                FleetTab::Enabled => server.enabled,
            })
        {
            count += 1;
            cards = cards.child(server_card(server, state, text_width, theme));
        }
    }
    if section == FleetSection::VirtualMachines {
        for (index, item) in state
            .fleet
            .virtual_machines
            .iter()
            .enumerate()
            .filter(|(_, item)| item.machine.registered && state.fleet.tab != FleetTab::Enabled)
        {
            count += 1;
            cards = cards.child(virtual_machine_card(index, item, state, text_width, theme));
        }
    }
    let has_containers = !state.swarm_controls.choices.is_empty()
        || state.swarm_controls.inventories.iter().any(|i| {
            if state.fleet.tab == FleetTab::Enabled {
                i.allocations
                    .iter()
                    .any(|a| matches!(a.request.domain.as_str(), "docker" | "podman"))
            } else {
                !i.allocations.is_empty() || !i.environments.is_empty()
            }
        });
    if count == 0
        && !(section == FleetSection::VirtualMachines
            && state.fleet.tab != FleetTab::Available
            && has_containers)
    {
        let empty = match (section, state.fleet.tab) {
            (FleetSection::AppServers, FleetTab::All) if state.fleet.loading => {
                "Loading app servers…"
            }
            (FleetSection::AppServers, FleetTab::All) => "No remote app servers connected.",
            (FleetSection::AppServers, FleetTab::Available) => "No app servers available.",
            (FleetSection::AppServers, FleetTab::Enabled) => "No app servers enabled.",
            (FleetSection::VirtualMachines, FleetTab::Available) => "No virtual machines added.",
            (FleetSection::VirtualMachines, FleetTab::Enabled) => {
                "No container configurations or instances. Use Add Compute Resource to register an image."
            }
            (FleetSection::VirtualMachines, _) => {
                "No compute resources. Use Add Compute Resource to get started."
            }
            (FleetSection::ResearchTools, _) => "No research tools available.",
        };
        cards = cards.child(
            text(empty)
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    content.push(cards);
    content
}

fn research_tool_permission_button(
    key: String,
    label: &'static str,
    selected: bool,
    enabled: bool,
    action: ResearchToolMutation,
    theme: ThemeStyle<'_>,
) -> El {
    let mut button = el()
        .focusable(enabled)
        .key(key)
        .role("radio")
        .label(format!(
            "{label} for {}: {}",
            action.id,
            if selected { "selected" } else { "not selected" }
        ))
        .size(104.0, 36.0)
        .center()
        .radius(8.0)
        .hover(theme.color("#303030"))
        .child(
            el().size(22.0, 22.0)
                .center()
                .radius(6.0)
                .continuous_corners()
                .fill(theme.color(if selected { "#3c513d" } else { "#242424" }))
                .border(
                    1.0,
                    theme.color(if selected { "#3c513d" } else { "#696969" }),
                )
                .child(if selected {
                    icon(&CHECK, 15.0).color(theme.color("#d8efd7"))
                } else {
                    el().size(0.0, 0.0)
                }),
        );
    if enabled {
        button = button
            .on_press(move |state: &mut State| start_research_tool_mutation(state, action.clone()));
    }
    button
}

fn render_research_tools(state: &State, theme: ThemeStyle<'_>) -> Vec<El> {
    let mut content = Vec::new();
    if !state.fleet.tools_error.is_empty() {
        content.push(
            text(state.fleet.tools_error.clone())
                .key("fleet-research-tools-error")
                .mt(10.0)
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let mut hosts = row()
        .key("fleet-research-tool-hosts")
        .w_full()
        .mt(14.0)
        .gaps(8.0, 8.0);
    for host in &state.fleet.tool_hosts {
        let id = host.id.clone();
        let active = id == state.fleet.selected_tool_host_id;
        hosts = hosts.child(
            el().key(format!("fleet-research-tool-host-{id}"))
                .role("button")
                .label(host.name.clone())
                .h(32.0)
                .px(12.0)
                .center()
                .radius(16.0)
                .fill(theme.color(if active { "#353535" } else { "#222222" }))
                .hover(theme.color("#393939"))
                .on_press(move |state: &mut State| state.fleet.selected_tool_host_id = id.clone())
                .child(
                    text(host.name.clone())
                        .font(ui_font(13.0, if active { 550.0 } else { 400.0 }))
                        .color(theme.color(if active { "#f2f2f2" } else { "#bdbdbd" })),
                ),
        );
    }
    content.push(hosts);
    let Some(host) = state
        .fleet
        .tool_hosts
        .iter()
        .find(|host| host.id == state.fleet.selected_tool_host_id)
    else {
        content.push(
            text(if state.fleet.tools_loading {
                "Loading research tools…"
            } else {
                "No app-server research tools are available."
            })
            .mt(18.0)
            .font(ui_font(14.0, 400.0))
            .color(theme.color("#969696")),
        );
        return content;
    };
    let divider = || el().w_full().h(1.0).fill(theme.color("#303030"));
    let header_font = ui_font(12.5, 500.0);
    let header_color = theme.color("#969696");
    let headers = row()
        .w_full()
        .h(34.0)
        .px(12.0)
        .center_y()
        .gap(12.0)
        .child(text("Tool").grow(1.0).font(header_font).color(header_color))
        .children(
            ["Allow", "Recommend", "Priority"]
                .into_iter()
                .map(|label| text(label).w(104.0).font(header_font).color(header_color)),
        );
    content.push(text("Guidance for local and remote execution. Allow: may install/use. Recommend: preferred but optional. Priority: top choice for a relevant task. Platform relevance follows the execution environment.").w_full().wrap().font(ui_font(13.0,400.0)).color(header_color));
    let mut tools = col()
        .key("fleet-research-tool-list")
        .w_full()
        .mt(16.0)
        .child(headers)
        .child(divider());
    let visible_tools = host.tools.iter().filter(|tool| match state.fleet.tab {
        FleetTab::All => true,
        FleetTab::Available => tool.preference == 1,
        FleetTab::Enabled => tool.preference == 2,
    });
    let mut visible_count = 0;
    for tool in visible_tools {
        visible_count += 1;
        let buttons = row().gap(8.0).children(
            ["Allow", "Recommend", "Priority"]
                .into_iter()
                .enumerate()
                .map(|(value, label)| {
                    research_tool_permission_button(
                        format!("fleet-tool-preference-{}-{}-{value}", host.id, tool.id),
                        label,
                        tool.preference == value as i32,
                        !state.fleet.tools_busy,
                        ResearchToolMutation {
                            host_id: host.id.clone(),
                            id: tool.id.clone(),
                            preference: value as i32,
                        },
                        theme,
                    )
                }),
        );
        tools = tools
            .child(
                row()
                    .key(format!("fleet-tool-row-{}-{}", host.id, tool.id))
                    .w_full()
                    .h(54.0)
                    .px(12.0)
                    .center_y()
                    .gap(12.0)
                    .child(
                        text(tool.name.clone())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(ui_font(14.0, 550.0))
                            .color(theme.color("#f2f2f2")),
                    )
                    .child(buttons),
            )
            .child(divider());
    }
    if visible_count == 0 {
        let message = match state.fleet.tab {
            FleetTab::All => "No research tools available on this app server.",
            FleetTab::Available => "No research tools recommended on this app server.",
            FleetTab::Enabled => "No priority research tools on this app server.",
        };
        tools = tools.child(
            text(message)
                .mt(14.0)
                .font(ui_font(14.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    content.push(tools);
    content
}

fn input_field(
    label: &'static str,
    key: &'static str,
    edit: &TextEdit,
    secure: bool,
    accessor: fn(&mut State) -> &mut TextEdit,
    theme: ThemeStyle<'_>,
) -> El {
    let mut input = text_input(edit, ui_font(14.5, 400.0))
        .key(key)
        .single_line()
        .w_full()
        .h(36.0)
        .padding(8.0)
        .radius(8.0)
        .continuous_corners()
        .fill(theme.color("#242424"))
        .color(theme.color("#e2e2e2"))
        .on_edit(accessor);
    if secure {
        input = input.secure();
    }
    col()
        .w_full()
        .gap(6.0)
        .child(
            text(label)
                .font(ui_font(14.0, 500.0))
                .color(theme.color("#d4d4d4")),
        )
        .child(input)
}

fn close_connect(state: &mut State) {
    if state.fleet.busy {
        return;
    }
    state.fleet.connect_dialog_open = false;
    state.fleet.code_edit.clear();
    state.fleet.error.clear();
}

pub(crate) fn connect_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let body = col().w_full().gap(12.0)
        .child(input_field("Tailscale HTTPS URL", "fleet-endpoint-input", &state.fleet.endpoint_edit, false,
            |state| &mut state.fleet.endpoint_edit, theme))
        .child(input_field("Authenticator Code", "fleet-token-input", &state.fleet.code_edit, false,
            |state| &mut state.fleet.code_edit, theme))
        .child(input_field("Display Name (optional)", "fleet-name-input", &state.fleet.display_name_edit, false,
            |state| &mut state.fleet.display_name_edit, theme))
        .child(text("Enter the current six-digit code from the authenticator entry shown by the remote app server's QR code. Both hosts must be on the same Tailscale network.")
            .font(ui_font(13.0, 400.0)).color(theme.color("#969696")).wrap())
        .child(text(state.fleet.error.clone()).font(ui_font(13.0, 400.0)).color(theme.color("#e07676")));
    let mut actions = row().w_full().child(el().grow(1.0)).child(
        form_button("Cancel", theme)
            .key("fleet-connect-cancel")
            .on_press(close_connect),
    );
    if !state.fleet.busy {
        actions = actions.child(
            form_button("Connect", theme)
                .key("fleet-connect-save")
                .on_press(|state: &mut State| {
                    let endpoint = state.fleet.endpoint_edit.text.trim().to_owned();
                    let code = state.fleet.code_edit.text.trim().to_owned();
                    let display_name = state.fleet.display_name_edit.text.trim().to_owned();
                    start_mutation(
                        state,
                        Mutation::Connect {
                            endpoint,
                            code,
                            display_name,
                        },
                    );
                }),
        );
    }
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "fleet-connect-dialog",
            title: "Add an App Server",
            width: 520.0,
            focus_return: "fleet-add-server",
        },
        body,
        actions,
        theme,
        close_connect,
    )
}

fn close_import(state: &mut State) {
    if state.fleet.busy {
        return;
    }
    state.fleet.import_dialog_open = false;
    state.fleet.import_generation = state.fleet.import_generation.wrapping_add(1);
    state.fleet.import_loading = false;
    state.fleet.import_devices.clear();
    state.fleet.import_selected = None;
    state.fleet.import_code_edit.clear();
    state.fleet.import_error.clear();
}

fn connect_import(state: &mut State) {
    let Some(device) = state.fleet.import_devices.iter().find(|device| {
        device.online && state.fleet.import_selected.as_deref() == Some(device.dns_name.as_str())
    }) else {
        state.fleet.import_error = "Select an online Tailscale device.".to_owned();
        return;
    };
    let endpoint =
        match fleet_connection::imported_endpoint(device, &state.fleet.import_port_edit.text) {
            Ok(endpoint) => endpoint,
            Err(error) => {
                state.fleet.import_error = error;
                return;
            }
        };
    let code = state.fleet.import_code_edit.text.trim().to_owned();
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        state.fleet.import_error = "Enter the current six-digit authenticator code.".to_owned();
        return;
    }
    state.fleet.import_error.clear();
    start_mutation(
        state,
        Mutation::Connect {
            endpoint,
            code,
            display_name: String::new(),
        },
    );
}

pub(crate) fn import_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let mut body = col().w_full().gap(12.0).child(
        text("Select an online device from this tailnet. On that host, keep the app server running and open its tray QR code to enable the Tailscale HTTPS link. Beale verifies the link and code before saving.")
            .font(ui_font(13.0, 400.0))
            .color(theme.color("#bdbdbd"))
            .wrap(),
    );
    if state.fleet.import_loading {
        body = body.child(
            text("Loading Tailscale devices…")
                .key("fleet-import-loading")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696")),
        );
    } else if state.fleet.import_devices.is_empty() && state.fleet.import_error.is_empty() {
        body = body.child(
            text("No other Tailscale devices are available.")
                .key("fleet-import-empty")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696")),
        );
    } else if !state.fleet.import_devices.is_empty() {
        let mut devices = col().w_full().gap(6.0);
        for (index, device) in state.fleet.import_devices.iter().enumerate() {
            let selected = state.fleet.import_selected.as_deref() == Some(&device.dns_name);
            let dns_name = device.dns_name.clone();
            let mut details = col().grow(1.0).min_w(0.0).gap(3.0).child(
                text(device.host_name.clone())
                    .fade_truncate()
                    .font(ui_font(14.0, 550.0))
                    .color(theme.color("#f2f2f2")),
            );
            details = details
                .child(
                    text(device.dns_name.clone())
                        .fade_truncate()
                        .font(ui_font(12.0, 400.0))
                        .color(theme.color("#969696")),
                )
                .child(
                    text(format!(
                        "{} · {}",
                        device.os_name,
                        if device.online { "Online" } else { "Offline" }
                    ))
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#bdbdbd")),
                );
            let action = if device.online {
                form_button(if selected { "Selected" } else { "Select" }, theme)
                    .key(format!("fleet-import-select-{index}"))
                    .on_press(move |state: &mut State| {
                        state.fleet.import_selected = Some(dns_name.clone());
                        state.fleet.import_error.clear();
                    })
            } else {
                text("Offline")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#969696"))
            };
            devices = devices.child(
                row()
                    .key(format!("fleet-import-device-{index}"))
                    .w_full()
                    .min_w(0.0)
                    .h(74.0)
                    .px(12.0)
                    .gap(12.0)
                    .center_y()
                    .radius(10.0)
                    .continuous_corners()
                    .border(
                        1.0,
                        theme.color(if selected { "#777777" } else { "#303030" }),
                    )
                    .child(details)
                    .child(action),
            );
        }
        body = body.child(
            col()
                .key("fleet-import-device-list")
                .w_full()
                .h(if state.fleet.import_selected.is_some() {
                    160.0
                } else {
                    260.0
                })
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(devices),
        );
    }
    if let Some(selected) = state.fleet.import_selected.as_ref() {
        body = body
            .child(
                text(format!("Selected: {selected}"))
                    .key("fleet-import-selected")
                    .font(ui_font(13.0, 500.0))
                    .color(theme.color("#d4d4d4")),
            )
            .child(input_field(
                "Tailscale HTTPS Port",
                "fleet-import-port-input",
                &state.fleet.import_port_edit,
                false,
                |state| &mut state.fleet.import_port_edit,
                theme,
            ))
            .child(
                text("Use the remote host's Tailscale Serve HTTPS port (43832 by default).")
                    .font(ui_font(12.0, 400.0))
                    .color(theme.color("#969696")),
            )
            .child(input_field(
                "Authenticator Code",
                "fleet-import-code-input",
                &state.fleet.import_code_edit,
                false,
                |state| &mut state.fleet.import_code_edit,
                theme,
            ));
    }
    if !state.fleet.import_error.is_empty() {
        body = body.child(
            text(state.fleet.import_error.clone())
                .key("fleet-import-error")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676"))
                .wrap(),
        );
    }
    let mut actions = row().w_full().gap(8.0).child(el().grow(1.0));
    if !state.fleet.busy && !state.fleet.import_loading {
        actions = actions.child(
            form_button("Refresh", theme)
                .key("fleet-import-refresh")
                .on_press(start_import),
        );
    }
    actions = actions.child(
        form_button("Cancel", theme)
            .key("fleet-import-cancel")
            .on_press(close_import),
    );
    if state.fleet.import_selected.is_some() && !state.fleet.busy {
        actions = actions.child(
            form_button("Connect", theme)
                .key("fleet-import-connect")
                .on_press(connect_import),
        );
    }
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "fleet-import-dialog",
            title: "Tailscale Import",
            width: 620.0,
            focus_return: "fleet-add-server",
        },
        body,
        actions,
        theme,
        close_import,
    )
}

fn close_details(state: &mut State) {
    if state.fleet.busy {
        return;
    }
    state.fleet.details_id = None;
    state.fleet.remove_confirm = false;
    state.fleet.error.clear();
}

pub(crate) fn details_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let server = state.fleet.details_id.as_ref().and_then(|id| {
        if id == "local" {
            Some(&state.fleet.local)
        } else {
            state.fleet.servers.iter().find(|server| server.id == *id)
        }
    });
    let mut body = col().w_full().gap(12.0);
    if let Some(server) = server {
        let [cpu, memory, disk] = resource_values(server, true);
        body = body
            .child(input_field(
                "Display Name (optional)",
                "fleet-details-name-input",
                &state.fleet.details_name_edit,
                false,
                |state| &mut state.fleet.details_name_edit,
                theme,
            ))
            .child(stat_row("Host PC", server.host_name.clone(), theme))
            .child(stat_row(
                "Tailscale Link",
                if server.endpoint.is_empty() {
                    "Unavailable".to_owned()
                } else {
                    server.endpoint.clone()
                },
                theme,
            ))
            .child(stat_row("OS", server.os_name.clone(), theme))
            .child(stat_row("CPU", cpu, theme))
            .child(stat_row("Memory", memory, theme))
            .child(stat_row("Disk", disk, theme))
            .child(stat_row(
                "Allowed Tools",
                if server.allowed_research_tools.is_empty() {
                    "None".to_owned()
                } else {
                    server.allowed_research_tools.len().to_string()
                },
                theme,
            ))
            .child(stat_row(
                "Contract",
                format!("v{}.{}", server.protocol_major, server.protocol_minor),
                theme,
            ))
            .child(stat_row(
                "Condition",
                if server.id == "local" {
                    if matches!(state.connection, ConnectionStatus::Connected { .. }) {
                        "Online".to_owned()
                    } else {
                        "Offline".to_owned()
                    }
                } else {
                    server.condition.clone()
                },
                theme,
            ))
            .child(
                text(server.condition_detail.clone())
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#969696"))
                    .wrap(),
            );
        if !server.allowed_research_tools.is_empty() {
            let allowed = server
                .allowed_research_tools
                .iter()
                .map(|tool| {
                    let where_allowed = match tool.preference {
                        1 => "Recommend",
                        2 => "Priority",
                        _ => "Allow",
                    };
                    format!("{} ({where_allowed})", tool.name)
                })
                .collect::<Vec<_>>()
                .join(", ");
            body = body.child(
                text(allowed)
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#bdbdbd"))
                    .wrap(),
            );
        }
    }
    if state.fleet.remove_confirm {
        body = body.child(
            text("Remove this saved app-server connection?")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#dca15f")),
        );
    }
    if !state.fleet.error.is_empty() {
        body = body.child(
            text(state.fleet.error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    let mut actions = row().w_full().gap(8.0);
    if state.fleet.remove_confirm {
        actions = actions.child(
            form_button("Keep", theme)
                .key("fleet-remove-cancel")
                .on_press(|state: &mut State| state.fleet.remove_confirm = false),
        );
        if !state.fleet.busy {
            actions = actions.child(
                form_button("Remove", theme)
                    .key("fleet-remove-confirm")
                    .on_press(|state: &mut State| {
                        if let Some(id) = state.fleet.details_id.clone() {
                            start_mutation(state, Mutation::Remove { id });
                        }
                    }),
            );
        }
    } else {
        if state.fleet.details_id.as_deref() != Some("local") {
            actions = actions.child(
                form_button("Remove", theme)
                    .key("fleet-remove")
                    .on_press(|state: &mut State| state.fleet.remove_confirm = true),
            );
        }
        actions = actions.child(el().grow(1.0)).child(
            form_button("Close", theme)
                .key("fleet-details-close")
                .on_press(close_details),
        );
        if !state.fleet.busy {
            actions = actions.child(
                form_button("Save Name", theme)
                    .key("fleet-details-save")
                    .on_press(|state: &mut State| {
                        if let Some(id) = state.fleet.details_id.clone() {
                            let display_name = state.fleet.details_name_edit.text.trim().to_owned();
                            if id == "local" {
                                start_mutation(state, Mutation::UpdateLocalName { display_name });
                                return;
                            }
                            if let Some(server) =
                                state.fleet.servers.iter().find(|server| server.id == id)
                            {
                                start_mutation(
                                    state,
                                    Mutation::Update {
                                        id,
                                        enabled: server.enabled,
                                        display_name,
                                    },
                                );
                            }
                        }
                    }),
            );
        }
    }
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "fleet-details-dialog",
            title: "App Server Details",
            width: 520.0,
            focus_return: "fleet-app-servers",
        },
        body,
        actions,
        theme,
        close_details,
    )
}

fn close_qr(state: &mut State) {
    state.fleet.qr_dialog_open = false;
    state.fleet.qr_generation = state.fleet.qr_generation.wrapping_add(1);
    state.fleet.qr_pixels = None;
    state.fleet.qr_loading = false;
    state.fleet.qr_error.clear();
    state.fleet.pairing = None;
    state.fleet.pairing_busy = false;
    state.fleet.pairing_error.clear();
    state.fleet.pairing_confirm = None;
}

pub(crate) fn qr_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let mut body = col().w_full().gap(12.0).child(
        text("Scan this QR code with an authenticator app. Beale sets up this host's Tailscale Serve HTTPS link when the QR opens. Use its current six-digit code to add this app server on another client.")
            .font(ui_font(13.5, 400.0)).color(theme.color("#bdbdbd")).wrap(),
    ).child(text("Keep this QR private; anyone who scans it can generate pairing codes.")
        .font(ui_font(13.0, 400.0)).color(theme.color("#969696")).wrap());
    if let Some(pixels) = &state.fleet.qr_pixels {
        let (width, height) = pixels.size();
        body = body.child(
            row().w_full().center().child(
                el().key("fleet-authenticator-qr")
                    .size(width as f32, height as f32)
                    .pixels(pixels),
            ),
        );
    } else if state.fleet.qr_loading {
        body = body.child(
            text("Loading QR code…")
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696")),
        );
    }
    if !state.fleet.qr_error.is_empty() {
        body = body.child(
            text(state.fleet.qr_error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676")),
        );
    }
    body = body.child(stat_row(
        "Tailscale Link",
        if state.fleet.local.endpoint.is_empty() {
            "Unavailable".to_owned()
        } else {
            state.fleet.local.endpoint.clone()
        },
        theme,
    ));
    if let Some(controls) = pairing_controls(state, theme) {
        body = body.child(controls);
    }
    if !state.fleet.pairing_error.is_empty() {
        body = body.child(
            text(state.fleet.pairing_error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676"))
                .wrap(),
        );
    }
    let actions = row().w_full().child(el().grow(1.0)).child(
        form_button("Close", theme)
            .key("fleet-qr-close")
            .on_press(close_qr),
    );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "fleet-qr-dialog",
            title: "Authenticator QR Code",
            width: 420.0,
            focus_return: "fleet-local-qr",
        },
        body,
        actions,
        theme,
        close_qr,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use beale_contracts::v1::FleetSystemResources;
    use rune::{Env, Runtime};

    #[test]
    fn research_tools_have_a_sidenav_item_and_separate_permissions() {
        let mut state = State {
            primary_view: PrimaryView::Fleet,
            fleet_section: FleetSection::ResearchTools,
            ..State::default()
        };
        state.fleet.tool_hosts.push(ResearchToolHost {
            id: "local".to_owned(),
            name: "Local App Server".to_owned(),
            tools: vec![
                beale_contracts::v1::FleetResearchTool {
                    id: "ripgrep".to_owned(),
                    name: "ripgrep".to_owned(),
                    category: "Source".to_owned(),
                    description: "Fast search across source and artifacts.".to_owned(),
                    preference: 1,
                },
                beale_contracts::v1::FleetResearchTool {
                    id: "example-vm-tool".to_owned(),
                    name: "Example VM Tool".to_owned(),
                    category: "Analysis".to_owned(),
                    description: "Example analysis tool.".to_owned(),
                    preference: 2,
                },
                beale_contracts::v1::FleetResearchTool {
                    id: "example-disabled-tool".to_owned(),
                    name: "Example Disabled Tool".to_owned(),
                    category: "Analysis".to_owned(),
                    description: "Example unavailable tool.".to_owned(),
                    preference: 0,
                },
            ],
        });
        let mut runtime = Runtime::new(
            state,
            |state, _| {
                let theme = state.appearance.style();
                col()
                    .child(sidenav(state, 220.0, theme))
                    .children(render(state, theme, 820.0))
            },
            (1100.0, 700.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("fleet-research-tools").is_some());
        assert!(runtime.find("research-tools-view-title").is_some());
        assert!(runtime.find("fleet-view-tabs").is_some());
        assert!(runtime.find("fleet-research-tool-list").is_some());
        assert!(runtime.find("fleet-tool-row-local-ripgrep").is_some());
        assert!(
            runtime
                .find("fleet-tool-row-local-example-vm-tool")
                .is_some()
        );
        assert!(
            runtime
                .find("fleet-tool-row-local-example-disabled-tool")
                .is_some()
        );
        assert!(
            runtime
                .find("fleet-tool-preference-local-ripgrep-1")
                .is_some()
        );
        assert!(
            runtime
                .find("fleet-tool-preference-local-ripgrep-2")
                .is_some()
        );
        assert!(runtime.find("fleet-tool-install-local-ripgrep").is_none());
        assert_eq!(
            FleetTab::All.label(FleetSection::ResearchTools),
            "All Research Tools"
        );
        assert_eq!(
            FleetTab::Available.label(FleetSection::ResearchTools),
            "Recommended"
        );
        assert_eq!(
            FleetTab::Enabled.label(FleetSection::ResearchTools),
            "Priority"
        );

        let (x, y) = runtime.find("fleet-tab-available").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.fleet.tab, FleetTab::Available);
        assert!(runtime.find("fleet-tool-row-local-ripgrep").is_some());
        assert!(
            runtime
                .find("fleet-tool-row-local-example-vm-tool")
                .is_none()
        );
        assert!(
            runtime
                .find("fleet-tool-row-local-example-disabled-tool")
                .is_none()
        );

        let (x, y) = runtime.find("fleet-tab-enabled").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.fleet.tab, FleetTab::Enabled);
        assert!(runtime.find("fleet-tool-row-local-ripgrep").is_none());
        assert!(
            runtime
                .find("fleet-tool-row-local-example-vm-tool")
                .is_some()
        );
        assert!(
            runtime
                .find("fleet-tool-row-local-example-disabled-tool")
                .is_none()
        );
    }

    #[test]
    fn app_server_resource_values_show_capacity_and_availability() {
        let mut server = fleet_connection::local_placeholder();
        server.resources = Some(FleetSystemResources {
            cpu_logical_cores: 8,
            memory_total_bytes: 32 * 1024 * 1024 * 1024,
            memory_available_bytes: 12 * 1024 * 1024 * 1024,
            disk_total_bytes: 512 * 1024 * 1024 * 1024,
            disk_available_bytes: 256 * 1024 * 1024 * 1024,
        });
        assert_eq!(
            resource_values(&server, false),
            ["8 logical cores", "32.0 GiB", "512.0 GiB"]
        );
        assert_eq!(
            resource_values(&server, true),
            [
                "8 logical cores",
                "12.0 GiB available / 32.0 GiB total",
                "256.0 GiB available / 512.0 GiB total",
            ]
        );
        server.resources = None;
        assert_eq!(resource_values(&server, false), ["Unavailable"; 3]);
    }

    #[test]
    fn hyper_v_card_uses_fleet_card_layout() {
        let item = VirtualMachineItem {
            host_id: "local".to_owned(),
            host_name: "Local App Server".to_owned(),
            machine: beale_contracts::v1::FleetVirtualMachine {
                id: "hyper-v:00000000-0000-4000-8000-000000000001".to_owned(),
                name: "Example VM".to_owned(),
                provider: "Hyper-V".to_owned(),
                state: "Off".to_owned(),
                generation: 2,
                enabled: true,
                all_workspaces: true,
                workspace_ids: Vec::new(),
                can_run: false,
                registered: true,
                used_for_discovery: true,
                used_for_validation: true,
                allow_auto_scaling: false,
            },
        };
        let mut state = State::default();
        state.fleet.virtual_machines.push(item);
        assert!(vm_workspace_scope_items(&state, 0)[0].selected);
        assert!(!state.fleet.virtual_machines[0].machine.can_run);
        let mut runtime = Runtime::new(
            state,
            |state, _| {
                virtual_machine_card(
                    0,
                    &state.fleet.virtual_machines[0],
                    state,
                    300.0,
                    state.appearance.style(),
                )
            },
            (300.0, 240.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(
            runtime
                .find("fleet-vm-card-local-hyper-v:00000000-0000-4000-8000-000000000001")
                .is_some()
        );
        assert!(runtime.find("fleet-vm-toggle-0").is_some());
        assert!(runtime.find("fleet-vm-badge-0").is_some());
        assert!(runtime.find("fleet-vm-scope-0").is_some());
        assert!(runtime.find("fleet-vm-run-0").is_some());
        assert!(runtime.find("fleet-vm-clone-0").is_none());
        assert_eq!(
            FleetTab::Available.label(FleetSection::VirtualMachines),
            "VMs"
        );
        assert_eq!(
            FleetTab::Enabled.label(FleetSection::VirtualMachines),
            "Containers"
        );
    }

    #[test]
    fn remote_issue_ignores_disabled_servers() {
        let mut fleet = FleetState::default();
        assert!(!fleet.has_local_issue());
        fleet.local.condition = "Offline".into();
        assert!(fleet.has_local_issue());
        fleet.local.condition = "Online".into();
        assert!(!fleet.has_local_issue());
        let mut server = fleet_connection::local_placeholder();
        server.id = "example-remote".into();
        server.condition = "Offline".into();
        server.enabled = false;
        fleet.servers.push(server);
        assert!(!fleet.has_remote_issue());
        fleet.servers[0].enabled = true;
        assert!(fleet.has_remote_issue());
        fleet.servers[0].condition = "Online".into();
        assert!(!fleet.has_remote_issue());
    }

    #[test]
    fn fleet_add_buttons_follow_view_tabs() {
        for (section, add_key) in [
            (FleetSection::AppServers, "fleet-add-server"),
            (FleetSection::VirtualMachines, "fleet-add-compute-resource"),
        ] {
            let state = State {
                primary_view: PrimaryView::Fleet,
                fleet_section: section,
                ..State::default()
            };
            let mut runtime =
                Runtime::new(state, crate::view, (1400.0, 800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (tabs, _) = runtime.presented("fleet-view-tabs").unwrap();
            let (add, _) = runtime.presented(add_key).unwrap();
            assert!(add[0] >= tabs[0] + tabs[2]);
            assert!(add[0] <= tabs[0] + tabs[2] + 24.0);
            assert!((add[1] + add[3] / 2.0 - tabs[1] - tabs[3] / 2.0).abs() < 8.0);
            assert_eq!(add[3], 36.0);
        }
    }

    #[test]
    fn discovered_vms_stay_in_add_dialog_until_registered() {
        let mut state = State {
            primary_view: PrimaryView::Fleet,
            fleet_section: FleetSection::VirtualMachines,
            ..State::default()
        };
        state.fleet.virtual_machines.push(VirtualMachineItem {
            host_id: "local".into(),
            host_name: "Example app server".into(),
            machine: beale_contracts::v1::FleetVirtualMachine {
                id: "hyper-v:00000000-0000-4000-8000-000000000001".into(),
                name: "Example VM".into(),
                provider: "Hyper-V".into(),
                state: "Off".into(),
                generation: 2,
                enabled: true,
                all_workspaces: true,
                ..Default::default()
            },
        });
        state.fleet.virtual_machines.push(VirtualMachineItem {
            host_id: "example-peer".into(),
            host_name: "Example peer server".into(),
            machine: beale_contracts::v1::FleetVirtualMachine {
                id: "hyper-v:00000000-0000-4000-8000-000000000002".into(),
                name: "Example VM".into(),
                provider: "Hyper-V".into(),
                state: "Off".into(),
                generation: 2,
                enabled: true,
                all_workspaces: true,
                ..Default::default()
            },
        });
        let mut runtime = Runtime::new(state, crate::view, (1000.0, 760.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("fleet-add-compute-resource").is_some());
        assert!(
            runtime
                .find("fleet-vm-card-local-hyper-v:00000000-0000-4000-8000-000000000001")
                .is_none()
        );

        runtime.update(|state, _| {
            state.fleet.add_resource_dialog_open = true;
            state.fleet.resource_type = ComputeResourceType::HyperV;
        });
        runtime.frame(0.0);
        assert!(runtime.find("fleet-add-compute-dialog").is_some());
        let (kind_selector, _) = runtime.presented("fleet-compute-type-select").unwrap();
        let (vm_selector, _) = runtime.presented("fleet-compute-vm-select").unwrap();
        let (dialog, _) = runtime.presented("fleet-add-compute-dialog").unwrap();
        assert!(vm_selector[0] > dialog[0] + dialog[2] * 0.5);
        assert!(
            (vm_selector[0] + vm_selector[2] - kind_selector[0] - kind_selector[2]).abs() < 2.0
        );
        assert!(runtime.find("fleet-compute-save").is_none());

        let (x, y) = runtime.find("fleet-compute-vm-select").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.fleet.vm_menu_open);
        assert!(runtime.find("selection-menu-item-0").is_some());
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.fleet.selected_vm,
            Some((
                "example-peer".into(),
                "hyper-v:00000000-0000-4000-8000-000000000002".into(),
            ))
        );
        assert!(!runtime.state.fleet.vm_menu_open);
        assert!(runtime.find("fleet-compute-save").is_some());

        runtime.update(|state, _| {
            state.fleet.add_resource_dialog_open = false;
            state.fleet.virtual_machines[0].machine.registered = true;
        });
        runtime.frame(0.0);
        assert!(
            runtime
                .find("fleet-vm-card-local-hyper-v:00000000-0000-4000-8000-000000000001")
                .is_some()
        );
    }

    #[test]
    fn compute_type_dropdown_and_image_field_work_at_minimum_size() {
        let mut state = State {
            primary_view: PrimaryView::Fleet,
            fleet_section: FleetSection::VirtualMachines,
            ..State::default()
        };
        state.fleet.add_resource_dialog_open = true;
        let mut runtime = Runtime::new(state, crate::view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("container-image").is_some());
        assert!(runtime.find("fleet-compute-save").is_some());
        assert!(!runtime.state.fleet.allow_auto_scaling);
        let (x, y) = runtime.find("fleet-compute-auto-scaling").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.state.fleet.allow_auto_scaling);
        let (input, _) = runtime.presented("container-image").unwrap();
        let (dialog, _) = runtime.presented("fleet-add-compute-dialog").unwrap();
        assert!((input[2] - 220.0).abs() < 1.0);
        assert!(input[0] >= dialog[0] && input[0] + input[2] <= dialog[0] + dialog[2]);
        let (docker_selector, _) = runtime.presented("fleet-compute-type-select").unwrap();
        let (hosts, _) = runtime.presented("container-host-select").unwrap();
        let (used_for, _) = runtime.presented("fleet-compute-used-for-select").unwrap();
        assert!(docker_selector[1] < hosts[1]);
        assert!(hosts[1] < used_for[1]);
        assert!(used_for[1] < input[1]);
        let (x, y) = runtime.find("fleet-compute-used-for-select").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.fleet.usage_menu_open);
        let (x, y) = runtime.find("selection-menu-item-0").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.fleet.resource_usage,
            ComputeUsage {
                discovery: false,
                validation: true
            }
        );
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.fleet.resource_usage,
            ComputeUsage {
                discovery: false,
                validation: true
            }
        );
        runtime.update(|state, _| state.fleet.usage_menu_open = false);
        runtime.frame(0.0);
        assert!(docker_selector[2] < input[2]);
        assert!((input[0] + input[2] - docker_selector[0] - docker_selector[2]).abs() < 2.0);
        let mut previous_width = docker_selector[2];
        for (index, kind) in [
            (3, ComputeResourceType::Tart),
            (1, ComputeResourceType::Podman),
        ] {
            let (x, y) = runtime.find("fleet-compute-type-select").unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(1.0);
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert!(runtime.state.fleet.resource_type_open);
            let (menu, _) = runtime.presented("selection-menu").unwrap();
            assert!(menu[2] < input[2]);
            let (x, y) = runtime
                .find(&format!("selection-menu-item-{index}"))
                .unwrap();
            runtime.pointer_move(x, y);
            runtime.frame(1.0);
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            runtime.frame(1.0);
            assert_eq!(runtime.state.fleet.resource_type, kind);
            assert!(!runtime.state.fleet.allow_auto_scaling);
            assert!(!runtime.state.fleet.resource_type_open);
            let (selector, _) = runtime.presented("fleet-compute-type-select").unwrap();
            assert!(if kind == ComputeResourceType::Tart {
                selector[2] < previous_width
            } else {
                selector[2] > previous_width
            });
            previous_width = selector[2];
            assert_eq!(
                runtime.find("fleet-compute-save").is_some(),
                kind == ComputeResourceType::Podman
            );
        }
    }

    #[test]
    fn partial_container_registration_keeps_compute_type_locked() {
        let mut state = State {
            primary_view: PrimaryView::Fleet,
            fleet_section: FleetSection::VirtualMachines,
            ..State::default()
        };
        state.fleet.add_resource_dialog_open = true;
        state.swarm_controls.container_edit_locked = true;
        let mut runtime = Runtime::new(state, crate::view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("fleet-compute-type-select").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(!runtime.state.fleet.resource_type_open);
        assert_eq!(
            runtime.state.fleet.resource_type,
            ComputeResourceType::Docker
        );
    }

    #[test]
    fn authenticator_uri_renders_a_scannable_square() {
        let pixels = qr_pixels("otpauth://totp/Beale:example?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Beale&algorithm=SHA1&digits=6&period=30").unwrap();
        let (width, height) = pixels.size();
        assert_eq!(width, height);
        assert!((120..=400).contains(&width));
    }

    #[test]
    fn locked_pairing_offers_rearm_and_destructive_controls_need_confirmation() {
        let mut state = State {
            primary_view: PrimaryView::Fleet,
            ..State::default()
        };
        state.fleet.qr_dialog_open = true;
        state.fleet.pairing = Some(FleetPairingStatus {
            locked: true,
            consecutive_failures: 10,
            failure_limit: 10,
            tokens: vec![beale_contracts::v1::FleetPairedToken {
                id: uuid::Uuid::nil().to_string(),
                label: "paired-client".to_owned(),
                created_at_ms: 1,
            }],
            issued_token: String::new(),
        });
        let mut runtime = Runtime::new(state, crate::view, (840.0, 900.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("fleet-qr-dialog").is_some());
        assert!(runtime.find("fleet-pairing-rearm").is_some());
        assert!(runtime.find("fleet-pairing-rotate").is_some());
        assert!(runtime.find("fleet-pairing-revoke-confirm").is_none());
        let (x, y) = runtime.find("fleet-pairing-revoke").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.fleet.pairing_confirm,
            Some(FleetPairingAdminAction::RevokeAll)
        );
        assert!(runtime.find("fleet-pairing-revoke-confirm").is_some());
        assert!(runtime.find("fleet-pairing-rearm").is_none());
        let (x, y) = runtime.find("fleet-pairing-cancel").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.frame(1.0);
        assert_eq!(runtime.state.fleet.pairing_confirm, None);
        assert!(runtime.find("fleet-pairing-rearm").is_some());
    }

    #[test]
    fn import_dialog_requires_selection_and_authenticator_code() {
        let mut state = State {
            primary_view: PrimaryView::Fleet,
            ..State::default()
        };
        state.fleet.import_dialog_open = true;
        state.fleet.import_devices = vec![
            TailnetDevice {
                dns_name: "server.example.ts.net".to_owned(),
                host_name: "Example server".to_owned(),
                os_name: "Linux".to_owned(),
                online: true,
            },
            TailnetDevice {
                dns_name: "offline.example.ts.net".to_owned(),
                host_name: "Offline example".to_owned(),
                os_name: "Windows".to_owned(),
                online: false,
            },
        ];
        let mut runtime = Runtime::new(state, crate::view, (840.0, 600.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("fleet-import-dialog").is_some());
        assert!(runtime.find("fleet-import-connect").is_none());
        assert!(runtime.find("fleet-import-select-1").is_none());
        let (x, y) = runtime.find("fleet-import-select-0").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.fleet.import_selected.as_deref(),
            Some("server.example.ts.net")
        );
        assert!(runtime.find("fleet-import-code-input").is_some());
        let (x, y) = runtime.find("fleet-import-connect").unwrap();
        runtime.pointer_move(x, y);
        runtime.frame(1.0);
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            runtime.state.fleet.import_error,
            "Enter the current six-digit authenticator code."
        );
    }
}
