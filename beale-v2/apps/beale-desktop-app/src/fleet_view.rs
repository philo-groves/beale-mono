use crate::design::{FadeText, SIDENAV_ACTIVE_FOREGROUND};
use beale_contracts::v1::{FleetPairingAdminAction, FleetPairingStatus, FleetSystemResources};
use qrcodegen::{QrCode, QrCodeEcc};
use rune::{Color, El, Icon, Pixels, ScrollSpec, TextEdit, col, el, icon, row, text, text_input};

use crate::{
    AUTH_HANDLE, ConnectionStatus, PrimaryView, SelectionMenu, State, ThemeStyle, ViewLocation,
    fleet_connection::{
        self, FleetServer, Mutation, MutationResult, TailnetDevice, VirtualMachineItem,
        VirtualMachineMutation,
    },
    form_button,
    form_controls::{
        icon_action_button, max_concurrent_agents_field, parse_max_concurrent_agents, toggle_button,
    },
    hive_inventory::{Container, ContainerEngine, LOCAL_HOST, Member, MemberId},
    hive_inventory_view::{self, InventoryView},
    icons::{
        CHEVRON_DOWN, CHEVRON_UP, DOCKER, FLEET, FLEET_APPLE, FLEET_LINUX, FLEET_QR,
        FLEET_VIRTUAL_MACHINE, FLEET_WINDOWS, HEXAGON_FILLED, PEN, PLUS, PODMAN,
    },
    modal_dialog, ui_font,
    workspace_creation::{field, row_with_control},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum FleetSection {
    #[default]
    AppServers,
    VirtualMachines,
    Clusters,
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
    HyperV,
    Tart,
}

impl ComputeResourceType {
    const ALL: [Self; 2] = [Self::HyperV, Self::Tart];

    fn label(self) -> &'static str {
        match self {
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
                FleetSection::VirtualMachines => "All Virtualization",
                FleetSection::Clusters => "All Clusters",
            },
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
    pub(crate) inventory_view: InventoryView,
    local: FleetServer,
    servers: Vec<FleetServer>,
    virtual_machines: Vec<VirtualMachineItem>,
    pub(crate) add_resource_dialog_open: bool,
    pub(crate) editing_vm: Option<(String, String)>,
    pub(crate) resource_type: ComputeResourceType,
    pub(crate) resource_type_open: bool,
    vm_enabled: bool,
    max_concurrent_agents: TextEdit,
    guest_username: TextEdit,
    guest_password: TextEdit,
    pub(crate) vm_menu_open: bool,
    selected_vm: Option<(String, String)>,
    vm_loading: bool,
    vm_busy: bool,
    vm_error: String,
    vm_generation: u64,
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
            inventory_view: InventoryView::default(),
            local: fleet_connection::local_placeholder(),
            servers: Vec::new(),
            virtual_machines: Vec::new(),
            add_resource_dialog_open: false,
            editing_vm: None,
            resource_type: ComputeResourceType::HyperV,
            resource_type_open: false,
            vm_enabled: true,
            max_concurrent_agents: TextEdit::new("1"),
            guest_username: TextEdit::new(""),
            guest_password: TextEdit::new("").secure(),
            vm_menu_open: false,
            selected_vm: None,
            vm_loading: false,
            vm_busy: false,
            vm_error: String::new(),
            vm_generation: 0,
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
    const ALL: [Self; 3] = [Self::AppServers, Self::Clusters, Self::VirtualMachines];

    fn index(self) -> usize {
        match self {
            Self::AppServers => 0,
            Self::VirtualMachines => 1,
            Self::Clusters => 2,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::AppServers => "App Servers",
            Self::VirtualMachines => "Virtualization",
            Self::Clusters => "Clusters",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::AppServers => "fleet-app-servers",
            Self::VirtualMachines => "fleet-virtual-machines",
            Self::Clusters => "fleet-clusters",
        }
    }

    pub(crate) fn glyph(self) -> &'static Icon {
        match self {
            Self::AppServers => &FLEET,
            Self::VirtualMachines => &FLEET_VIRTUAL_MACHINE,
            Self::Clusters => &crate::icons::WORKSPACE_SURFACES,
        }
    }
}

impl FleetState {
    pub(crate) fn cluster_resources<'a>(
        &self,
        server_ids: impl IntoIterator<Item = &'a str>,
    ) -> Option<FleetSystemResources> {
        let mut seen = std::collections::HashSet::new();
        let mut total = FleetSystemResources::default();
        let (mut cpu_known, mut memory_known, mut disk_known) = (true, true, true);
        for id in server_ids {
            if !seen.insert(id) {
                continue;
            }
            let server = if id == LOCAL_HOST {
                &self.local
            } else {
                self.servers.iter().find(|server| server.id == id)?
            };
            let resources = server.resources.as_ref()?;
            cpu_known &= resources.cpu_logical_cores != 0;
            memory_known &= resources.memory_total_bytes != 0;
            disk_known &= resources.disk_total_bytes != 0;
            total.cpu_logical_cores = total
                .cpu_logical_cores
                .checked_add(resources.cpu_logical_cores)?;
            total.memory_total_bytes = total
                .memory_total_bytes
                .checked_add(resources.memory_total_bytes)?;
            total.memory_available_bytes = total
                .memory_available_bytes
                .checked_add(resources.memory_available_bytes)?;
            total.disk_total_bytes = total
                .disk_total_bytes
                .checked_add(resources.disk_total_bytes)?;
            total.disk_available_bytes = total
                .disk_available_bytes
                .checked_add(resources.disk_available_bytes)?;
        }
        if seen.is_empty() {
            return None;
        }
        if !cpu_known {
            total.cpu_logical_cores = 0;
        }
        if !memory_known {
            total.memory_total_bytes = 0;
        }
        if !disk_known {
            total.disk_total_bytes = 0;
        }
        Some(total)
    }

    pub(crate) fn inventory_members(&self) -> Vec<Member> {
        let mut members = vec![Member {
            id: MemberId::Server {
                id: LOCAL_HOST.into(),
            },
            label: server_name(&self.local).to_owned(),
        }];
        members.extend(self.servers.iter().map(|server| Member {
            id: MemberId::Server {
                id: server.id.clone(),
            },
            label: server_name(server).to_owned(),
        }));
        members.extend(
            self.virtual_machines
                .iter()
                .filter(|item| item.machine.registered)
                .map(|item| Member {
                    id: MemberId::Vm {
                        host: item.host_id.clone(),
                        id: item.machine.id.clone(),
                    },
                    label: format!("{} · {}", item.machine.name, item.host_name),
                }),
        );
        members.extend(
            self.inventory_view
                .inventory
                .containers
                .iter()
                .map(|item| Member {
                    id: MemberId::Container { id: item.id },
                    label: format!("{} · {}", item.name, self.container_host_name(&item.host)),
                }),
        );
        members
    }

    pub(crate) fn container_host_name(&self, host: &str) -> &str {
        if host == LOCAL_HOST {
            server_name(&self.local)
        } else {
            self.servers
                .iter()
                .find(|server| server.id == host)
                .map_or("Unavailable app server", server_name)
        }
    }

    fn displayed_local_server(&self, connection: &ConnectionStatus) -> FleetServer {
        let mut local = self.local.clone();
        local.condition = match *connection {
            ConnectionStatus::Connected { .. } if local.condition == "Incompatible" => {
                "Incompatible"
            }
            ConnectionStatus::Connected { major, minor } => {
                (local.protocol_major, local.protocol_minor) = (major, minor);
                "Online"
            }
            ConnectionStatus::Incompatible { version } => {
                (local.protocol_major, local.protocol_minor) = version.unwrap_or_default();
                "Incompatible"
            }
            ConnectionStatus::Connecting => "Checking",
            ConnectionStatus::Offline | ConnectionStatus::InvalidAddress => "Offline",
        }
        .to_owned();
        local
    }

    pub(crate) fn has_local_issue(&self) -> bool {
        matches!(
            self.local.condition.as_str(),
            "Offline" | "Issue" | "Incompatible"
        )
    }

    pub(crate) fn has_remote_issue(&self) -> bool {
        self.servers.iter().any(|server| {
            server.enabled
                && matches!(
                    server.condition.as_str(),
                    "Offline" | "Issue" | "Incompatible"
                )
        })
    }

    fn apply_virtual_machine_snapshot(
        &mut self,
        snapshot: fleet_connection::VirtualMachineSnapshot,
    ) {
        self.virtual_machines = snapshot.items;
        self.servers = snapshot
            .servers
            .into_iter()
            .map(|mut server| {
                if let Some(current) = self.servers.iter().find(|current| {
                    current.id == server.id
                        && current.endpoint == server.endpoint
                        && current.enabled == server.enabled
                }) {
                    server.condition.clone_from(&current.condition);
                    server
                        .condition_detail
                        .clone_from(&current.condition_detail);
                    server.resources.clone_from(&current.resources);
                }
                if server.condition.is_empty() {
                    server.condition = "Checking".to_owned();
                }
                server
            })
            .collect();
        self.vm_error = snapshot.error;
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
        && matches!(
            state.fleet_section,
            FleetSection::VirtualMachines | FleetSection::Clusters
        )
    {
        if AUTH_HANDLE.get().is_some() {
            state.fleet.inventory_view.load();
        }
        start_virtual_machine_load(state);
        return;
    }
    if state.primary_view != PrimaryView::Fleet || state.fleet_section != FleetSection::AppServers {
        return;
    }
    start_server_load(state);
}

fn start_server_load(state: &mut State) {
    if state.fleet.loading || state.fleet.busy {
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
        || state
            .fleet
            .last_status_check
            .is_some_and(|checked| checked.elapsed() < std::time::Duration::from_secs(15))
    {
        return;
    }
    if state.primary_view == PrimaryView::Fleet && state.fleet_section == FleetSection::AppServers {
        state.fleet.last_status_check = Some(std::time::Instant::now());
        start_server_load(state);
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
                    state.fleet.apply_virtual_machine_snapshot(snapshot);
                }
                Err(_) => state.fleet.vm_error = "Could not initialize VM inventory.".to_owned(),
            }
            // VM discovery replaces the saved server roster; refresh its live resource reports next.
            if state.primary_view == PrimaryView::Fleet
                && state.fleet_section == FleetSection::Clusters
            {
                start_server_load(state);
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
    let edit = state
        .fleet
        .editing_vm
        .clone()
        .filter(|(host, id)| host == &action.host_id && id == &action.id);
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize VM settings.".to_owned())
            .and_then(|runtime| runtime.block_on(fleet_connection::mutate_virtual_machine(action)));
        handle.update(move |state, _| {
            state.fleet.vm_busy = false;
            match result {
                Ok(()) => {
                    if edit.is_some() && state.fleet.editing_vm == edit {
                        close_edit_vm(state);
                    }
                    start_virtual_machine_load(state);
                }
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
        used_for_discovery: item.machine.used_for_discovery,
        used_for_validation: item.machine.used_for_validation,
        max_concurrent_agents: item.machine.max_concurrent_agents.max(1),
        guest_username: String::new(),
        guest_password: String::new(),
    }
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

pub(crate) fn start_qr(state: &mut State) {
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
        (FleetTab::All, _) | (_, FleetSection::Clusters) => section.glyph(),
        (FleetTab::Available, FleetSection::VirtualMachines) => &FLEET_VIRTUAL_MACHINE,
        (FleetTab::Enabled, FleetSection::VirtualMachines) => &DOCKER,
        (FleetTab::Available, FleetSection::AppServers) => &PLUS,
        (FleetTab::Enabled, FleetSection::AppServers) => &crate::icons::CHECK,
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

pub(crate) fn stat_row(label: &'static str, value: String, theme: ThemeStyle<'_>) -> El {
    row()
        .w_full()
        .h(32.0)
        .center_y()
        .gap(8.0)
        .child(
            text(label)
                .grow(1.0)
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#969696")),
        )
        .child(
            text(value.clone())
                .shrink()
                .fade_truncate()
                .help_when_truncated(value)
                .font(ui_font(13.0, 500.0))
                .color(theme.color("#f2f2f2")),
        )
}

fn auto_scaling_stat(enabled: bool, theme: ThemeStyle<'_>) -> El {
    stat_row(
        "Auto-Scaling",
        if enabled { "On" } else { "Off" }.to_owned(),
        theme,
    )
}

pub(crate) fn stat_block(
    rows: impl IntoIterator<Item = El>,
    theme: ThemeStyle<'_>,
    has_footer: bool,
) -> El {
    let divider = || el().w_full().h(1.0).fill(theme.color("#303030"));
    let mut block = col().w_full().mt(12.0).child(divider());
    for row in rows {
        block = block.child(row);
    }
    block = block.child(el().grow(1.0));
    if has_footer {
        block = block.child(divider());
    }
    block
}

impl FleetState {
    pub(crate) fn execution_server_name(&self, id: &str) -> String {
        let server = if id == beale_contracts::compute::LOCAL_HOST {
            Some(&self.local)
        } else {
            self.servers.iter().find(|server| server.id == id)
        };
        server.map_or_else(|| id.to_owned(), |server| server_name(server).to_owned())
    }
}

fn server_name(server: &FleetServer) -> &str {
    if server.display_name.is_empty() {
        &server.host_name
    } else {
        &server.display_name
    }
}

fn contract_version(server: &FleetServer) -> Option<String> {
    (server.protocol_major != 0)
        .then(|| format!("v{}.{}", server.protocol_major, server.protocol_minor))
}

fn server_card_status(server: &FleetServer) -> (&'static str, String) {
    let (color, suffix) = match server.condition.as_str() {
        "Online" => (crate::HEALTHY_RING_COLOR, ""),
        "Incompatible" => (crate::PROVIDER_WARNING_COLOR, "incompatible"),
        "Offline" | "Issue" => (crate::PROVIDER_ERROR_COLOR, "unavailable"),
        "Checking" => ("#969696", ""),
        _ => ("#969696", "unavailable"),
    };
    let label = match (contract_version(server), suffix) {
        (Some(version), "") => version,
        (Some(version), suffix) => format!("{version}, {suffix}"),
        (None, "") => "Contract unknown".to_owned(),
        (None, suffix) => format!("Contract {suffix}"),
    };
    (color, label)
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

fn resource_values(resources: Option<&FleetSystemResources>, detailed: bool) -> [String; 3] {
    let Some(resources) = resources else {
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
            format!("{} ({})", resource_size(total), resource_size(available))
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

pub(crate) fn resource_rows(
    resources: Option<&FleetSystemResources>,
    theme: ThemeStyle<'_>,
) -> [El; 3] {
    let [cpu, memory, disk] = resource_values(resources, false);
    [
        stat_row("CPU", cpu, theme),
        stat_row("Memory (Available)", memory, theme),
        stat_row("Disk (Available)", disk, theme),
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
    let (status_color, contract_label) = server_card_status(server);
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
    let mut edit = icon_action_button(
        format!("fleet-server-edit-{details_id}"),
        format!("Edit {}", server_name(server)),
        &PEN,
        theme,
    );
    if state.fleet.busy {
        edit = edit.focusable(false).opacity(0.5);
    } else {
        edit = edit.on_press(move |state: &mut State| open_server_edit(state, &details_id));
    }
    col()
        .key(format!("fleet-server-card-{}", server.id))
        .w_full()
        .min_w(0.0)
        .px(12.0)
        .pt(16.0)
        .pb(14.0)
        .radius(crate::design::CARD_RADIUS)
        .continuous_corners()
        .border(1.0, theme.color("#2a2a2a"))
        .child(
            row()
                .w_full()
                .min_h(40.0)
                .gap(10.0)
                .center_y()
                .child(server_mark(server, theme))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(crate::design::faded_lines(
                            server_name(server),
                            ui_font(16.0, 600.0),
                            theme.color("#f2f2f2"),
                            2,
                            (text_width - CARD_MARK_WIDTH - 40.0).max(1.0),
                        ))
                        .child(
                            row()
                                .w_full()
                                .center_y()
                                .gap(6.0)
                                .child(
                                    icon(&HEXAGON_FILLED, 8.0)
                                        .min_w(8.0)
                                        .color(theme.color(status_color))
                                        .role("img")
                                        .label(server.condition.clone())
                                        .help(server.condition.clone()),
                                )
                                .child(
                                    text(contract_label)
                                        .min_w(0.0)
                                        .font(ui_font(13.0, 400.0))
                                        .color(theme.color("#969696"))
                                        .fade_truncate(),
                                ),
                        ),
                )
                .child(edit),
        )
        .child(stat_block(
            resource_rows(server.resources.as_ref(), theme),
            theme,
            true,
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
                }),
        )
}

fn virtualization_card(
    name: &str,
    mark: El,
    stats: impl IntoIterator<Item = El>,
    edit: El,
    text_width: f32,
    theme: ThemeStyle<'_>,
) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .min_h(170.0)
        .px(12.0)
        .pt(16.0)
        .pb(14.0)
        .radius(crate::design::CARD_RADIUS)
        .continuous_corners()
        .border(1.0, theme.color("#2a2a2a"))
        .child(
            row()
                .w_full()
                .min_h(40.0)
                .gap(10.0)
                .center_y()
                .child(mark)
                .child(
                    crate::design::faded_lines(
                        name,
                        ui_font(16.0, 600.0),
                        theme.color("#f2f2f2"),
                        2,
                        (text_width - CARD_MARK_WIDTH - 40.0).max(1.0),
                    )
                    .grow(1.0)
                    .min_w(0.0),
                )
                .child(edit),
        )
        .child(stat_block(stats, theme, false).grow(1.0))
}

fn virtual_machine_card(
    index: usize,
    item: &VirtualMachineItem,
    state: &State,
    text_width: f32,
    theme: ThemeStyle<'_>,
) -> El {
    let host_id = item.host_id.clone();
    let vm_id = item.machine.id.clone();
    let mut edit = icon_action_button(
        format!("fleet-vm-edit-{host_id}-{vm_id}"),
        format!("Edit {}", item.machine.name),
        &PEN,
        theme,
    );
    if state.fleet.vm_busy {
        edit = edit.focusable(false).opacity(0.5);
    } else {
        edit = edit.on_press(move |state: &mut State| open_edit_vm(state, &host_id, &vm_id));
    }
    let tart = item.machine.provider == "Tart";
    let mark = el()
        .size(40.0, 40.0)
        .center()
        .child(
            icon(
                if tart {
                    &FLEET_VIRTUAL_MACHINE
                } else {
                    &FLEET_WINDOWS
                },
                28.0,
            )
            .color(theme.color(if tart { "#c8c8c8" } else { "#0078d4" })),
        )
        .child(
            el().key(format!("fleet-vm-badge-{index}"))
                .absolute(18.0, 27.0)
                .size(22.0, 13.0)
                .center()
                .radius(6.5)
                .continuous_corners()
                .fill(theme.color("#191919"))
                .border(1.0, theme.color("#2a2a2a"))
                .child(
                    text("VM")
                        .font(ui_font(9.0, 650.0))
                        .color(theme.color("#f2f2f2")),
                ),
        );
    let stats = [
        stat_row("Host", item.host_name.clone(), theme),
        stat_row("Source", item.machine.provider.clone(), theme),
        stat_row(
            "Generation",
            if tart {
                "—".to_owned()
            } else {
                item.machine.generation.to_string()
            },
            theme,
        ),
        stat_row(
            "Max Concurrent Agents",
            item.machine.max_concurrent_agents.max(1).to_string(),
            theme,
        )
        .key(format!("fleet-vm-max-agents-{index}")),
    ];
    virtualization_card(&item.machine.name, mark, stats, edit, text_width, theme).key(format!(
        "fleet-vm-card-{}-{}",
        item.host_id, item.machine.id
    ))
}

fn container_card(item: &Container, state: &State, text_width: f32, theme: ThemeStyle<'_>) -> El {
    let id = item.id;
    let (glyph, color) = match item.engine {
        ContainerEngine::Docker => (&DOCKER, "#019bc6"),
        ContainerEngine::Podman => (&PODMAN, "#892ca0"),
    };
    let mark = el()
        .size(40.0, 40.0)
        .center()
        .child(icon(glyph, 40.0).color(theme.color(color)));
    let stats = [
        stat_row(
            "App Server",
            state.fleet.container_host_name(&item.host).to_owned(),
            theme,
        ),
        stat_row("Engine", item.engine.label().to_owned(), theme),
        stat_row("Image", item.image.clone(), theme),
        stat_row(
            "Max Concurrent Agents",
            item.max_concurrent_agents.to_string(),
            theme,
        )
        .key(format!("hive-container-max-agents-{id}")),
        auto_scaling_stat(item.allow_auto_scaling, theme),
    ];
    let edit = icon_action_button(
        format!("hive-container-edit-{id}"),
        format!("Edit {}", item.name),
        &PEN,
        theme,
    )
    .on_press(move |s: &mut State| s.fleet.inventory_view.start_container(Some(id)));
    virtualization_card(&item.name, mark, stats, edit, text_width, theme)
        .key(format!("hive-container-{id}"))
}

fn open_add_vm(state: &mut State) {
    state.fleet.max_concurrent_agents = TextEdit::new("1");
    state.fleet.add_resource_dialog_open = true;
    state.fleet.resource_type = ComputeResourceType::HyperV;
    state.fleet.resource_type_open = false;
    state.fleet.guest_username.clear();
    state.fleet.guest_password.clear();
    state.fleet.vm_menu_open = false;
    state.fleet.selected_vm = None;
    start_virtual_machine_load(state);
}

fn close_add_compute_resource(state: &mut State) {
    if !state.fleet.vm_busy {
        state.fleet.add_resource_dialog_open = false;
        state.fleet.resource_type_open = false;
        state.fleet.vm_menu_open = false;
        state.fleet.guest_password.clear();
    }
}

fn open_edit_vm(state: &mut State, host_id: &str, vm_id: &str) {
    let Some(item) = state.fleet.virtual_machines.iter().find(|item| {
        item.host_id == host_id && item.machine.id == vm_id && item.machine.registered
    }) else {
        return;
    };
    state.fleet.editing_vm = Some((host_id.to_owned(), vm_id.to_owned()));
    state.fleet.vm_enabled = item.machine.enabled;
    state.fleet.max_concurrent_agents =
        TextEdit::new(item.machine.max_concurrent_agents.max(1).to_string());
    state.fleet.guest_username.clear();
    state.fleet.guest_password.clear();
    state.fleet.vm_error.clear();
}

pub(crate) fn close_edit_vm(state: &mut State) {
    if !state.fleet.vm_busy && state.fleet.editing_vm.take().is_some() {
        state.fleet.guest_username.clear();
        state.fleet.guest_password.clear();
    }
}

fn edited_vm(state: &State) -> Option<&VirtualMachineItem> {
    let (host, id) = state.fleet.editing_vm.as_ref()?;
    state
        .fleet
        .virtual_machines
        .iter()
        .find(|item| &item.host_id == host && &item.machine.id == id && item.machine.registered)
}

fn vm_edit_action(state: &State) -> Result<VirtualMachineMutation, &'static str> {
    let item = edited_vm(state).ok_or("This virtual machine is no longer available.")?;
    let mut action = virtual_machine_mutation(item);
    action.enabled = state.fleet.vm_enabled;
    action.max_concurrent_agents = parse_max_concurrent_agents(&state.fleet.max_concurrent_agents)?;
    if item.machine.provider == "Hyper-V" {
        let username = &state.fleet.guest_username.text;
        let password = &state.fleet.guest_password.text;
        if username.is_empty() != password.is_empty() {
            return Err(
                "Enter both guest credential fields or leave both blank to use saved credentials.",
            );
        }
        action.guest_username.clone_from(username);
        action.guest_password.clone_from(password);
    }
    Ok(action)
}

fn save_vm_edit(state: &mut State) {
    if state.fleet.vm_busy || state.fleet.vm_loading {
        return;
    }
    match vm_edit_action(state) {
        Ok(action) => {
            start_virtual_machine_mutation(state, action);
            state.fleet.guest_password.clear();
        }
        Err(message) => state.fleet.vm_error = message.to_owned(),
    }
}

pub(crate) fn edit_vm_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let mut body = col().w_full().gap(12.0);
    let mut actions = row()
        .w_full()
        .gap(8.0)
        .child(el().grow(1.0))
        .child(modal_dialog::footer_button("Cancel", theme).on_press(close_edit_vm));
    if let Some(item) = edited_vm(state) {
        let mut rows = vec![
            stat_row("Virtual Machine", item.machine.name.clone(), theme),
            stat_row("Host", item.host_name.clone(), theme),
        ];
        let mut enabled = toggle_button(
            "fleet-edit-vm-enabled",
            "Enable virtual machine",
            state.fleet.vm_enabled,
            !state.fleet.vm_busy,
            theme,
        );
        if !state.fleet.vm_busy {
            enabled = enabled
                .on_press(|state: &mut State| state.fleet.vm_enabled = !state.fleet.vm_enabled);
        }
        rows.push(crate::workspace_creation::row_with_control(
            "Enabled",
            "Make this registered VM available for guest commands.",
            enabled,
            theme,
        ));
        if item.machine.provider == "Hyper-V" {
            rows.extend(hyperv_guest_fields(state, theme));
        } else {
            rows.push(
                text("Start this VM in Tart and configure Tart Guest Agent for guest commands.")
                    .wrap(),
            );
        }
        rows.push(vm_max_concurrent_agents_field(state, theme));
        body = body.child(crate::settings_form_card(rows, theme));
        if !state.fleet.vm_busy
            && !state.fleet.vm_loading
            && (state.fleet.vm_enabled != item.machine.enabled
                || state.fleet.max_concurrent_agents.text
                    != item.machine.max_concurrent_agents.max(1).to_string()
                || !state.fleet.guest_username.text.is_empty()
                || !state.fleet.guest_password.text.is_empty())
        {
            actions = actions.child(
                modal_dialog::footer_button("Save", theme)
                    .key("fleet-edit-vm-save")
                    .on_press(save_vm_edit),
            );
        }
    } else {
        body = body.child(text("This virtual machine is no longer available.").wrap());
    }
    if !state.fleet.vm_error.is_empty() {
        body = body.child(
            text(state.fleet.vm_error.clone())
                .color(theme.color("#e07676"))
                .wrap(),
        );
    }
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "fleet-edit-vm-dialog",
            title: "Edit VM",
            width: 640.0,
            focus_return: "fleet-add-compute-resource",
        },
        body,
        actions,
        theme,
        close_edit_vm,
    )
}

fn unregistered_machines(state: &State) -> Vec<&VirtualMachineItem> {
    let provider = match state.fleet.resource_type {
        ComputeResourceType::HyperV => "Hyper-V",
        ComputeResourceType::Tart => "Tart",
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
    let max_concurrent_agents =
        match parse_max_concurrent_agents(&state.fleet.max_concurrent_agents) {
            Ok(value) => value,
            Err(message) => {
                state.fleet.vm_error = message.to_owned();
                return;
            }
        };
    let mut action = virtual_machine_mutation(item);
    action.max_concurrent_agents = max_concurrent_agents;
    action.guest_username = state.fleet.guest_username.text.clone();
    action.guest_password = state.fleet.guest_password.text.clone();
    start_virtual_machine_mutation(state, action);
    state.fleet.guest_password.clear();
    if state.fleet.vm_busy {
        state.fleet.add_resource_dialog_open = false;
    }
}

fn vm_max_concurrent_agents_field(state: &State, theme: ThemeStyle<'_>) -> El {
    max_concurrent_agents_field(
        &state.fleet.max_concurrent_agents,
        "fleet-vm-max-concurrent-agents",
        theme,
        |state| &mut state.fleet.max_concurrent_agents,
    )
}

fn hyperv_guest_fields(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    [
        crate::workspace_creation::row_with_control(
            "Guest Username",
            "Optional Windows account for PowerShell Direct. Leave both fields blank to keep saved credentials or use configured SSH.",
            crate::workspace_creation::field(
                &state.fleet.guest_username,
                "fleet-compute-guest-username",
                "Guest username",
                "Guest username",
                theme,
                |state| &mut state.fleet.guest_username,
            ),
            theme,
        ),
        crate::workspace_creation::row_with_control(
            "Guest Password",
            "Stored on the owning app server for guest commands.",
            text_input(&state.fleet.guest_password, ui_font(14.0, 400.0))
                .key("fleet-compute-guest-password")
                .label("Guest password")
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
        ),
    ]
}

pub(crate) fn add_compute_resource_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let selected_type = state.fleet.resource_type;
    let mut type_selector = row()
        .key("fleet-compute-type-select")
        .role("button")
        .label(format!("Management Tool: {}", selected_type.label()))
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
    {
        type_selector = type_selector.on_press(|state: &mut State| {
            state.fleet.vm_menu_open = false;
            state.fleet.resource_type_open = !state.fleet.resource_type_open;
        });
    }
    let mut rows = vec![crate::workspace_creation::row_with_control(
        "Management Tool",
        "Select the software that manages the virtual machine.",
        type_selector,
        theme,
    )];
    match selected_type {
        ComputeResourceType::HyperV | ComputeResourceType::Tart => {
            if selected_type == ComputeResourceType::HyperV {
                rows.extend(hyperv_guest_fields(state, theme));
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
                "Choose a VM you have set up. Start it in its management tool before running guest commands.",
                selection,
                theme,
            ));
        }
    }
    rows.push(vm_max_concurrent_agents_field(state, theme));
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(crate::settings_form_card(rows, theme));
    if !state.fleet.vm_error.is_empty() {
        body = body.child(text(state.fleet.vm_error.clone()).color(theme.color("#e07676")));
    }
    let mut actions = row().w_full().gap(8.0).child(el().grow(1.0)).child(
        modal_dialog::footer_button("Cancel", theme)
            .key("fleet-compute-cancel")
            .on_press(close_add_compute_resource),
    );
    if !state.fleet.vm_busy {
        actions = match selected_type {
            ComputeResourceType::HyperV | ComputeResourceType::Tart
                if unregistered_machines(state).iter().any(|item| {
                    state.fleet.selected_vm.as_ref()
                        == Some(&(item.host_id.clone(), item.machine.id.clone()))
                }) =>
            {
                actions.child(
                    modal_dialog::footer_button("Add VM", theme)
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
            title: "Add VM",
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
            title: "Management Tool",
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
                    state.fleet.guest_username.clear();
                    state.fleet.guest_password.clear();
                    state.fleet.selected_vm = None;
                    state.fleet.resource_type_open = false;
                    state.fleet.vm_menu_open = false;
                }
            },
        ),
    )
    .modal(true, |state: &mut State| {
        state.fleet.resource_type_open = false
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
    if section == FleetSection::Clusters {
        return hive_inventory_view::clusters(state, theme, fleet_columns(page_width));
    }
    let containers_tab =
        section == FleetSection::VirtualMachines && state.fleet.tab == FleetTab::Enabled;
    type AddAction = (&'static str, &'static str, &'static str, fn(&mut State));
    let add_actions: [Option<AddAction>; 2] = match section {
        FleetSection::AppServers => [
            Some((
                "fleet-add-server",
                "Add App Server",
                "Add an app server",
                |state| {
                    crate::toggle_selection_menu(state, SelectionMenu::FleetAdd);
                },
            )),
            None,
        ],
        FleetSection::VirtualMachines => [
            (!containers_tab).then_some((
                "fleet-add-compute-resource",
                "Add VM",
                "Add VM",
                open_add_vm,
            )),
            (state.fleet.tab != FleetTab::Available).then_some((
                "hive-add-container",
                "Add Container",
                "Add Container",
                |state| state.fleet.inventory_view.start_container(None),
            )),
        ],
        FleetSection::Clusters => [None, None],
    };
    let action_count = add_actions.iter().flatten().count();
    let action_gap = 8.0;
    let action_width = |label: &str| crate::design::segmented_tab_width(label, true);
    let add_width = add_actions
        .iter()
        .flatten()
        .map(|(_, label, _, _)| action_width(label))
        .sum::<f32>()
        + action_gap * action_count.saturating_sub(1) as f32;
    let tab_widths =
        FleetTab::ALL.map(|tab| crate::design::segmented_tab_width(tab.label(section), true));
    let labeled_width = crate::design::segmented_group_width(&tab_widths);
    let add_gap = if action_count > 0 { 12.0 } else { 0.0 };
    let compact = page_width
        < crate::titled_view_tabs_width(section.label(), labeled_width) + add_gap + add_width;
    let displayed_width = if compact {
        crate::design::segmented_group_width(&[crate::design::CONTROL_HEIGHT; 3])
    } else {
        labeled_width
    };
    let title_tabs_wrap =
        page_width < crate::titled_view_tabs_width(section.label(), displayed_width);
    let add_wraps = action_count > 0
        && page_width
            < crate::titled_view_tabs_width(section.label(), displayed_width) + add_gap + add_width;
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
    if action_count > 0 {
        let actions = row()
            .gap(action_gap)
            .children(
                add_actions
                    .into_iter()
                    .flatten()
                    .map(|(key, label, help, action)| {
                        crate::workspace_view::header_add_button(
                            key,
                            label,
                            help,
                            action_width(label),
                            theme,
                            action,
                            true,
                        )
                    }),
            );
        header = if add_wraps {
            col()
                .w_full()
                .gap(8.0)
                .child(header)
                .child(row().w_full().child(el().grow(1.0)).child(actions))
        } else {
            header.child(actions)
        };
    }
    let mut content = vec![header];

    if section == FleetSection::VirtualMachines {
        content.extend(hive_inventory_view::load_error(state, theme));
        content.extend(hive_inventory_view::inventory_notice(state, theme));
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
    if section == FleetSection::VirtualMachines
        && !containers_tab
        && !state.fleet.vm_error.is_empty()
    {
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
            let local = state.fleet.displayed_local_server(&state.connection);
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
    if section == FleetSection::VirtualMachines && !containers_tab {
        for (index, item) in state
            .fleet
            .virtual_machines
            .iter()
            .enumerate()
            .filter(|(_, item)| item.machine.registered)
        {
            count += 1;
            cards = cards.child(virtual_machine_card(index, item, state, text_width, theme));
        }
    }
    if section == FleetSection::VirtualMachines && state.fleet.tab != FleetTab::Available {
        for container in &state.fleet.inventory_view.inventory.containers {
            count += 1;
            cards = cards.child(container_card(container, state, text_width, theme));
        }
    }
    if count == 0 {
        let empty = match (section, state.fleet.tab) {
            (FleetSection::AppServers, FleetTab::All) if state.fleet.loading => {
                "Loading app servers…"
            }
            (FleetSection::AppServers, FleetTab::All) => "No remote app servers connected.",
            (FleetSection::AppServers, FleetTab::Available) => "No app servers available.",
            (FleetSection::AppServers, FleetTab::Enabled) => "No app servers enabled.",
            (FleetSection::VirtualMachines, FleetTab::Available) => "No virtual machines added.",
            (FleetSection::VirtualMachines, FleetTab::Enabled) => "No containers added.",
            (FleetSection::VirtualMachines, FleetTab::All) => {
                "No virtual machines or containers added."
            }
            (FleetSection::Clusters, _) => unreachable!(),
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
        .label(label)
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
    let rows = [
        row_with_control(
            "Tailscale HTTPS URL",
            "The app server’s HTTPS address on your Tailscale network.",
            field(
                &state.fleet.endpoint_edit,
                "fleet-endpoint-input",
                "Tailscale HTTPS URL",
                "https://server.example.ts.net",
                theme,
                |state| &mut state.fleet.endpoint_edit,
            )
            .label("Tailscale HTTPS URL"),
            theme,
        ),
        row_with_control(
            "Authenticator Code",
            "The current six-digit code for the remote app server.",
            field(
                &state.fleet.code_edit,
                "fleet-token-input",
                "Authenticator code",
                "Six-digit code",
                theme,
                |state| &mut state.fleet.code_edit,
            )
            .label("Authenticator Code"),
            theme,
        ),
        row_with_control(
            "Display Name (optional)",
            "A name for this app server on this Desktop.",
            field(
                &state.fleet.display_name_edit,
                "fleet-name-input",
                "Display name",
                "Display name",
                theme,
                |state| &mut state.fleet.display_name_edit,
            )
            .label("Display Name"),
            theme,
        ),
    ];
    let mut body = col()
        .w_full()
        .gap(12.0)
        .child(crate::settings_form_card(rows, theme));
    if !state.fleet.error.is_empty() {
        body = body.child(
            text(state.fleet.error.clone())
                .font(ui_font(13.0, 400.0))
                .color(theme.color("#e07676"))
                .wrap(),
        );
    }
    let mut actions = row().w_full().gap(8.0).child(el().grow(1.0)).child(
        modal_dialog::footer_button("Cancel", theme)
            .key("fleet-connect-cancel")
            .on_press(close_connect),
    );
    if !state.fleet.busy {
        actions = actions.child(
            modal_dialog::footer_button("Connect", theme)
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
            title: "Add App Server",
            width: 640.0,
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
            modal_dialog::footer_button("Refresh", theme)
                .key("fleet-import-refresh")
                .on_press(start_import),
        );
    }
    actions = actions.child(
        modal_dialog::footer_button("Cancel", theme)
            .key("fleet-import-cancel")
            .on_press(close_import),
    );
    if state.fleet.import_selected.is_some() && !state.fleet.busy {
        actions = actions.child(
            modal_dialog::footer_button("Connect", theme)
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

fn open_server_edit(state: &mut State, id: &str) {
    if state.fleet.busy {
        return;
    }
    let server = if id == LOCAL_HOST {
        Some(&state.fleet.local)
    } else {
        state.fleet.servers.iter().find(|server| server.id == id)
    };
    if let Some(server) = server {
        state.fleet.details_name_edit = TextEdit::new(&server.display_name);
        state.fleet.details_id = Some(id.to_owned());
        state.fleet.remove_confirm = false;
        state.fleet.error.clear();
    }
}

pub(crate) fn details_dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let local = state.fleet.displayed_local_server(&state.connection);
    let server = state.fleet.details_id.as_ref().and_then(|id| {
        if id == "local" {
            Some(&local)
        } else {
            state.fleet.servers.iter().find(|server| server.id == *id)
        }
    });
    let mut body = col().w_full().gap(12.0);
    if let Some(server) = server {
        let [cpu, memory, disk] = resource_values(server.resources.as_ref(), true);
        body = body
            .child(crate::settings_form_card(
                [row_with_control(
                    "Display Name (optional)",
                    "A name for this app server on this Desktop.",
                    field(
                        &state.fleet.details_name_edit,
                        "fleet-details-name-input",
                        "Display name",
                        "Display name",
                        theme,
                        |state| &mut state.fleet.details_name_edit,
                    )
                    .label("Display Name"),
                    theme,
                )],
                theme,
            ))
            .child(crate::settings_form_card(
                [
                    stat_row("Host PC", server.host_name.clone(), theme),
                    stat_row(
                        "Tailscale Link",
                        if server.endpoint.is_empty() {
                            "Unavailable".to_owned()
                        } else {
                            server.endpoint.clone()
                        },
                        theme,
                    ),
                    stat_row("OS", server.os_name.clone(), theme),
                    stat_row("CPU", cpu, theme),
                    stat_row("Memory", memory, theme),
                    stat_row("Disk", disk, theme),
                    stat_row(
                        "Contract",
                        contract_version(server).unwrap_or_else(|| "Unavailable".to_owned()),
                        theme,
                    ),
                    stat_row("Condition", server.condition.clone(), theme),
                ],
                theme,
            ));
        if !server.condition_detail.is_empty() {
            body = body.child(
                text(server.condition_detail.clone())
                    .font(ui_font(13.0, 400.0))
                    .color(theme.color("#969696"))
                    .wrap(),
            );
        }
    } else {
        body = body.child(text("This app server is no longer available.").wrap());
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
            modal_dialog::footer_button("Keep", theme)
                .key("fleet-remove-cancel")
                .on_press(|state: &mut State| state.fleet.remove_confirm = false),
        );
        if !state.fleet.busy {
            actions = actions.child(
                modal_dialog::footer_button("Remove", theme)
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
                modal_dialog::footer_button("Remove", theme)
                    .key("fleet-remove")
                    .on_press(|state: &mut State| state.fleet.remove_confirm = true),
            );
        }
        actions = actions.child(el().grow(1.0)).child(
            modal_dialog::footer_button("Cancel", theme)
                .key("fleet-details-close")
                .on_press(close_details),
        );
        if !state.fleet.busy {
            actions = actions.child(
                modal_dialog::footer_button("Save", theme)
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
            title: "Edit App Server",
            width: 640.0,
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
        modal_dialog::footer_button("Close", theme)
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
    use crate::{view, visual_preview};
    use rune::{Env, Runtime};

    #[test]
    fn vm_inventory_refresh_keeps_verified_server_health() {
        let mut fleet = FleetState::default();
        let mut remote = fleet.local.clone();
        remote.id = "example-remote".into();
        remote.endpoint = "https://example.test".into();
        remote.condition = "Online".into();
        remote.condition_detail = "Connected.".into();
        fleet.servers.push(remote.clone());

        let mut saved = remote.clone();
        saved.condition.clear();
        saved.condition_detail.clear();
        fleet.apply_virtual_machine_snapshot(fleet_connection::VirtualMachineSnapshot {
            items: Vec::new(),
            servers: vec![saved.clone()],
            error: String::new(),
        });
        assert_eq!(fleet.servers[0].condition, "Online");
        assert_eq!(fleet.servers[0].condition_detail, "Connected.");
        assert!(!fleet.has_remote_issue());

        saved.endpoint = "https://other.example.test".into();
        fleet.apply_virtual_machine_snapshot(fleet_connection::VirtualMachineSnapshot {
            items: Vec::new(),
            servers: vec![saved],
            error: String::new(),
        });
        assert_eq!(fleet.servers[0].condition, "Checking");
        assert!(!fleet.has_remote_issue());

        fleet.servers[0].condition = "Offline".into();
        assert!(fleet.has_remote_issue());
        fleet.servers[0].enabled = false;
        assert!(!fleet.has_remote_issue());
    }

    #[test]
    fn server_card_opens_header_edit_for_local_and_remote_servers() {
        for remote in [false, true] {
            let mut state = visual_preview::fixture("fleet");
            let id = if remote {
                let mut server = state.fleet.local.clone();
                server.id = "example-remote".into();
                server.display_name = "Example Remote".into();
                state.fleet.servers.push(server);
                "example-remote"
            } else {
                LOCAL_HOST
            };
            let mut runtime = Runtime::new(state, view, (1000.0, 650.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (x, y) = runtime.find(&format!("fleet-server-edit-{id}")).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(3.0);
            assert_eq!(runtime.state.fleet.details_id.as_deref(), Some(id));
            assert_eq!(
                runtime.state.fleet.details_name_edit.text,
                if remote {
                    "Example Remote"
                } else {
                    "Example research host"
                }
            );
            assert!(runtime.find("fleet-details-name-input").is_some());
            assert!(runtime.find("fleet-details-save").is_some());
            assert_eq!(runtime.find("fleet-remove").is_some(), remote);
        }
    }

    #[test]
    fn manual_add_fields_remain_accessible() {
        for width in [840.0, 1280.0] {
            let mut runtime = Runtime::new(
                visual_preview::fixture("fleet"),
                view,
                (width, 650.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            let (x, y) = runtime.find("fleet-add-server").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
            let (x, y) = runtime.find("selection-menu-item-0").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(2.0);
            assert!(runtime.find("fleet-connect-dialog").is_some());
            let (url_x, url_y) = runtime.find("fleet-endpoint-input").unwrap();
            let (code_x, code_y) = runtime.find("fleet-token-input").unwrap();
            let (name_x, name_y) = runtime.find("fleet-name-input").unwrap();
            assert!(url_y < code_y && code_y < name_y);
            assert!((url_x - code_x).abs() < 1.0 && (code_x - name_x).abs() < 1.0);
            assert!(runtime.find("fleet-connect-save").is_some());
            let (x, y) = runtime.find("fleet-connect-cancel").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(3.0);
        }
    }

    #[test]
    fn cluster_resources_sum_distinct_members_and_keep_missing_reports_explicit() {
        const GIB: u64 = 1 << 30;
        let mut fleet = FleetState::default();
        fleet.local.resources = Some(FleetSystemResources {
            cpu_logical_cores: 8,
            memory_total_bytes: 32 * GIB,
            memory_available_bytes: 16 * GIB,
            disk_total_bytes: 512 * GIB,
            disk_available_bytes: 256 * GIB,
        });
        let mut remote = fleet.local.clone();
        remote.id = "example-remote".into();
        remote.resources = Some(FleetSystemResources {
            cpu_logical_cores: 4,
            memory_total_bytes: 16 * GIB,
            memory_available_bytes: 4 * GIB,
            disk_total_bytes: 1024 * GIB,
            disk_available_bytes: 512 * GIB,
        });
        fleet.servers.push(remote);
        assert_eq!(fleet.cluster_resources([LOCAL_HOST]), fleet.local.resources);
        let total = fleet
            .cluster_resources([LOCAL_HOST, "example-remote", LOCAL_HOST])
            .unwrap();
        assert_eq!(
            resource_values(Some(&total), false),
            [
                "12 logical cores",
                "48.0 GiB (20.0 GiB)",
                "1.5 TiB (768.0 GiB)",
            ]
        );
        assert!(fleet.cluster_resources([]).is_none());
        assert!(
            fleet
                .cluster_resources([LOCAL_HOST, "example-missing"])
                .is_none()
        );
        let resources = fleet.servers[0].resources.as_mut().unwrap();
        resources.memory_total_bytes = 0;
        resources.memory_available_bytes = 0;
        resources.disk_available_bytes = 0;
        let total = fleet
            .cluster_resources([LOCAL_HOST, "example-remote"])
            .unwrap();
        assert_eq!(
            resource_values(Some(&total), false),
            ["12 logical cores", "Unavailable", "1.5 TiB (256.0 GiB)",]
        );
        fleet.servers[0]
            .resources
            .as_mut()
            .unwrap()
            .cpu_logical_cores = u32::MAX;
        assert!(
            fleet
                .cluster_resources([LOCAL_HOST, "example-remote"])
                .is_none()
        );
        fleet.servers[0].resources = None;
        assert!(
            fleet
                .cluster_resources([LOCAL_HOST, "example-remote"])
                .is_none()
        );
    }

    #[test]
    fn vm_edit_updates_guest_credentials_and_preserves_saved_settings() {
        let state = visual_preview::fixture("vms");
        let item = &state.fleet.virtual_machines[0];
        let key = format!("fleet-vm-edit-{}-{}", item.host_id, item.machine.id);
        let mut runtime = Runtime::new(state, view, (840.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find(&key).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("fleet-edit-vm-dialog").is_some());
        assert!(runtime.find("fleet-vm-max-concurrent-agents").is_some());
        assert_eq!(runtime.state.fleet.max_concurrent_agents.text, "1");
        assert!(runtime.find("fleet-edit-vm-auto-scaling").is_none());
        assert!(
            vm_edit_action(&runtime.state)
                .unwrap()
                .guest_password
                .is_empty()
        );
        runtime.state.fleet.guest_username.text = "ExampleUser".into();
        assert!(vm_edit_action(&runtime.state).is_err());
        runtime.state.fleet.guest_password.text = "example-password".into();
        let updated = vm_edit_action(&runtime.state).unwrap();
        let item = edited_vm(&runtime.state).unwrap();
        assert_eq!(updated.guest_username, "ExampleUser");
        assert_eq!(updated.guest_password, "example-password");
        assert_eq!(updated.enabled, item.machine.enabled);
        assert_eq!(updated.all_workspaces, item.machine.all_workspaces);
        assert_eq!(updated.workspace_ids, item.machine.workspace_ids);
        let was_enabled = item.machine.enabled;
        let (x, y) = runtime.find("fleet-edit-vm-enabled").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(2.0);
        let updated = vm_edit_action(&runtime.state).unwrap();
        assert_eq!(updated.enabled, !was_enabled);
        assert_eq!(updated.max_concurrent_agents, 1);
        assert_eq!(
            updated.workspace_ids,
            edited_vm(&runtime.state).unwrap().machine.workspace_ids
        );
        let mut runtime = Runtime::new(runtime.state, view, (840.0, 800.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("fleet-edit-vm-save").is_some());
    }

    #[test]
    fn vm_agent_limit_loads_saves_and_preserves_other_mutations_for_both_providers() {
        for provider in ["Hyper-V", "Tart"] {
            let mut state = visual_preview::fixture("vms");
            let item = &mut state.fleet.virtual_machines[0];
            item.machine.provider = provider.into();
            item.machine.max_concurrent_agents = 4;
            let host = item.host_id.clone();
            let id = item.machine.id.clone();
            assert_eq!(virtual_machine_mutation(item).max_concurrent_agents, 4);
            open_edit_vm(&mut state, &host, &id);
            assert_eq!(state.fleet.max_concurrent_agents.text, "4");
            state
                .fleet
                .max_concurrent_agents
                .replace_text("6".to_owned());
            let action = vm_edit_action(&state).unwrap();
            assert_eq!(action.max_concurrent_agents, 6);
            assert!(action.guest_username.is_empty());
            let mut runtime = Runtime::new(state, view, (840.0, 800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            assert!(runtime.find("fleet-edit-vm-save").is_some());
            runtime
                .state
                .fleet
                .max_concurrent_agents
                .replace_text("0".to_owned());
            assert!(vm_edit_action(&runtime.state).is_err());
            runtime
                .state
                .fleet
                .max_concurrent_agents
                .replace_text("4294967296".to_owned());
            assert!(vm_edit_action(&runtime.state).is_err());
        }
    }

    #[test]
    fn virtualization_cards_align_their_actions_and_keep_container_editing() {
        let mut state = visual_preview::fixture("vms");
        state.fleet.inventory_view.inventory.containers[0].host = "server-example".into();
        let id = state.fleet.inventory_view.inventory.containers[0].id;
        let edit_key = format!("hive-container-edit-{id}");
        let vm = &state.fleet.virtual_machines[0];
        let vm_edit_key = format!("fleet-vm-edit-{}-{}", vm.host_id, vm.machine.id);
        let mut runtime = Runtime::new(state, view, (1000.0, 650.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (_, vm_y) = runtime.find(&vm_edit_key).unwrap();
        let (edit_x, edit_y) = runtime.find(&edit_key).unwrap();
        assert!(runtime.find(&format!("hive-container-{id}")).is_some());
        assert!(
            (vm_y - edit_y).abs() < 1.0,
            "header edit centers differ: {vm_y} and {edit_y}"
        );
        assert!(runtime.find("fleet-vm-toggle-0").is_none());
        assert!(runtime.find("fleet-vm-scope-0").is_none());
        let (_, vm_limit_y) = runtime.find("fleet-vm-max-agents-0").unwrap();
        let (_, container_limit_y) = runtime
            .find(&format!("hive-container-max-agents-{id}"))
            .unwrap();
        assert!(vm_y < vm_limit_y);
        assert!(edit_y < container_limit_y);
        runtime.pointer_down(edit_x, edit_y);
        runtime.pointer_up(edit_x, edit_y);
        runtime.frame(1.0);
        assert!(runtime.find("hive-container-image").is_some());
    }

    #[test]
    fn virtualization_actions_follow_the_selected_tab() {
        for width in [840.0, 1280.0] {
            let mut runtime = Runtime::new(
                visual_preview::fixture("vms"),
                view,
                (width, 650.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            let (vm_x, vm_y) = runtime.find("fleet-add-compute-resource").unwrap();
            let (container_x, container_y) = runtime.find("hive-add-container").unwrap();
            assert!(vm_x < container_x && (vm_y - container_y).abs() < 1.0);
            assert!(runtime.find("fleet-vm-toggle-0").is_none());
            assert!(runtime.find("fleet-vm-max-agents-0").is_some());
            assert!(runtime.find("fleet-vm-run-0").is_none());

            runtime.pointer_down(vm_x, vm_y);
            runtime.pointer_up(vm_x, vm_y);
            runtime.frame(0.0);
            let (_, tool_y) = runtime.find("fleet-compute-type-select").unwrap();
            let (_, machine_y) = runtime.find("fleet-compute-vm-select").unwrap();
            assert!(runtime.find("fleet-compute-auto-scaling").is_none());
            assert!(runtime.find("fleet-vm-max-concurrent-agents").is_some());
            assert_eq!(runtime.state.fleet.max_concurrent_agents.text, "1");
            assert!(tool_y < machine_y);
            assert!(runtime.find("fleet-compute-guest-username").is_some());
            assert!(runtime.find("fleet-compute-used-for-select").is_none());

            for (tab, has_vm, has_container) in [
                (FleetTab::Available, true, false),
                (FleetTab::Enabled, false, true),
            ] {
                let mut state = visual_preview::fixture("vms");
                state.fleet.select_tab(FleetSection::VirtualMachines, tab);
                let mut runtime = Runtime::new(state, view, (width, 650.0), Env::new(true, 1.0));
                runtime.frame(0.0);
                assert_eq!(runtime.find("fleet-add-compute-resource").is_some(), has_vm);
                assert_eq!(runtime.find("hive-add-container").is_some(), has_container);
            }
        }
    }

    #[test]
    fn server_card_shows_reported_contract_and_connection_suffixes() {
        let fleet = FleetState::default();
        let local =
            fleet.displayed_local_server(&ConnectionStatus::Connected { major: 3, minor: 2 });
        assert_eq!(server_card_status(&local).1, "v3.2");

        let mut incompatible = fleet.displayed_local_server(&ConnectionStatus::Incompatible {
            version: Some((2, 1)),
        });
        assert_eq!(server_card_status(&incompatible).1, "v2.1, incompatible");
        incompatible.condition = "Offline".to_owned();
        assert_eq!(server_card_status(&incompatible).1, "v2.1, unavailable");

        let offline = fleet.displayed_local_server(&ConnectionStatus::Offline);
        assert_eq!(server_card_status(&offline).1, "Contract unavailable");
    }
}
