use rune::Tx;
use rune::{
    Cx, El, FileDialogOptions, Icon, ScrollSpec, TextEdit, col, el, icon, row, text, text_input,
};
use uuid::Uuid;

use crate::{
    SelectionMenu, State, ThemeStyle,
    design::FadeText,
    extensions_view::{workspace_scope_button, workspace_scope_label},
    fleet_view::{resource_rows, stat_block, stat_row},
    form_button,
    form_controls::{
        checkbox, icon_action_button, max_concurrent_agents_field, parse_max_concurrent_agents,
    },
    hive_inventory::{
        Cluster, Container, ContainerEngine, Edit, Inventory, LOCAL_HOST, LOCAL_ONLY, Member,
        MemberId, WorkspaceScope,
    },
    icons::{CLOSE, FLEET, PEN, WORKSPACE_SURFACES},
    in_place_menu::MenuItem,
    modal_dialog, selection_button, settings_form_card, toggle_selection_menu, ui_font,
    workspace_creation::{field, row_with_control},
};

#[derive(Default)]
pub(crate) struct InventoryView {
    pub(crate) inventory: Inventory,
    editor: Option<Editor>,
    load_error: bool,
    scope_error: String,
    revision: u64,
    busy: bool,
}

struct Editor {
    revision: u64,
    id: Uuid,
    existing: bool,
    name: TextEdit,
    value: Draft,
    error: String,
    notice: String,
    confirm_remove: bool,
    drafting: bool,
    draft_request_id: Option<Uuid>,
    draft_cancel: Option<tokio::sync::oneshot::Sender<()>>,
    draft_transcript: Vec<beale_contracts::compute::DockerfileDraftEvent>,
    generated_source: Option<String>,
    generated_prompt: Option<String>,
}

enum Draft {
    Cluster {
        members: Vec<Member>,
        scope: WorkspaceScope,
    },
    Container {
        engine: ContainerEngine,
        host: String,
        image: Box<TextEdit>,
        dockerfile: Box<TextEdit>,
        dockerfile_instructions: Box<TextEdit>,
        image_preset: ContainerImage,
        max_concurrent_agents: Box<TextEdit>,
        allow_auto_scaling: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClusterMemberField {
    InferenceServers,
    VirtualMachines,
    Containers,
}

impl ClusterMemberField {
    const ALL: [Self; 3] = [
        Self::InferenceServers,
        Self::VirtualMachines,
        Self::Containers,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::InferenceServers => "Inference Servers",
            Self::VirtualMachines => "Virtual Machines",
            Self::Containers => "Containers",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::InferenceServers => "hive-cluster-inference-servers",
            Self::VirtualMachines => "hive-cluster-virtual-machines",
            Self::Containers => "hive-cluster-containers",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::InferenceServers => "App servers that route model inference for this cluster.",
            Self::VirtualMachines => "Registered VMs in Hive Virtualization.",
            Self::Containers => "Container definitions saved in Hive Virtualization.",
        }
    }

    fn includes(self, id: &MemberId) -> bool {
        matches!(
            (self, id),
            (Self::InferenceServers, MemberId::Server { .. })
                | (Self::VirtualMachines, MemberId::Vm { .. })
                | (Self::Containers, MemberId::Container { .. })
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ContainerImage {
    Ubuntu,
    Debian,
    Alpine,
    Fedora,
    Other,
    Dockerfile,
}

impl ContainerImage {
    fn choices(engine: ContainerEngine) -> &'static [Self] {
        match engine {
            ContainerEngine::Docker => &[
                Self::Ubuntu,
                Self::Debian,
                Self::Alpine,
                Self::Fedora,
                Self::Other,
                Self::Dockerfile,
            ],
            ContainerEngine::Podman => &[
                Self::Fedora,
                Self::Ubuntu,
                Self::Debian,
                Self::Alpine,
                Self::Other,
                Self::Dockerfile,
            ],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ubuntu => "Ubuntu",
            Self::Debian => "Debian",
            Self::Alpine => "Alpine Linux",
            Self::Fedora => "Fedora",
            Self::Other => "Other",
            Self::Dockerfile => "Dockerfile",
        }
    }

    fn reference(self, engine: ContainerEngine) -> Option<&'static str> {
        match (self, engine) {
            (Self::Ubuntu, _) => Some("docker.io/library/ubuntu:latest"),
            (Self::Debian, _) => Some("docker.io/library/debian:latest"),
            (Self::Alpine, _) => Some("docker.io/library/alpine:latest"),
            (Self::Fedora, ContainerEngine::Docker) => Some("docker.io/library/fedora:latest"),
            (Self::Fedora, ContainerEngine::Podman) => Some("quay.io/fedora/fedora:latest"),
            (Self::Other | Self::Dockerfile, _) => None,
        }
    }

    fn from_reference(engine: ContainerEngine, image: &str) -> Self {
        Self::choices(engine)
            .iter()
            .copied()
            .find(|preset| preset.reference(engine) == Some(image))
            .unwrap_or(Self::Other)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ContainerField {
    Engine,
    Image,
    Host,
}

impl ContainerField {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Engine => "Engine",
            Self::Image => "Image",
            Self::Host => "Runs On",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Engine => "hive-container-engine",
            Self::Image => "hive-container-image",
            Self::Host => "hive-container-host",
        }
    }
}

impl InventoryView {
    pub(crate) fn load(&mut self) {
        self.request(None);
    }

    fn request(&mut self, edit: Option<Edit>) {
        if self.busy {
            return;
        }
        let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
            return;
        };
        self.busy = true;
        if let Some(editor) = self.editor.as_mut() {
            editor.notice.clear();
        }
        let editing = edit.is_some();
        let editor_id = self.editor.as_ref().map(|e| e.id);
        let owner_steps = edit
            .as_ref()
            .map(|edit| crate::hive_inventory::owner_steps(&self.inventory, edit))
            .unwrap_or_default();
        let generated_instructions = self
            .editor
            .as_ref()
            .and_then(Editor::generated_instructions);
        let mutation = edit.map(|edit| self.mutation(edit));
        std::thread::spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| ("Could not initialize Hive connection.".to_owned(), None))
                .and_then(|runtime| {
                    runtime.block_on(async {
                        if let Some(beale_contracts::compute::Mutation {
                            edit: Edit::SaveContainer(container),
                            ..
                        }) = &mutation
                        {
                            let repaired = crate::hive_inventory::validate_or_repair(
                                container.clone(),
                                generated_instructions,
                                |candidate| async move {
                                    crate::hive_inventory::validate_dockerfile_hosts(&candidate)
                                        .await
                                },
                                |instructions, source, diagnostic| async move {
                                    crate::hive_inventory::repair_dockerfile(
                                        &instructions,
                                        &source,
                                        &diagnostic,
                                    )
                                    .await
                                },
                            )
                            .await?;
                            if let Some(source) = repaired {
                                return Ok(Err(source));
                            }
                        }
                        // The owning app server accepts the definition before
                        // this inventory refers to it.
                        for step in owner_steps.iter().filter(|step| step.required) {
                            crate::hive_inventory::apply_on_owner(step)
                                .await
                                .map_err(|message| (message, None))?;
                        }
                        let snapshot = crate::hive_inventory::request(mutation)
                            .await
                            .map_err(|message| (message, None))?;
                        for step in owner_steps.iter().filter(|step| !step.required) {
                            let _ = crate::hive_inventory::apply_on_owner(step).await;
                        }
                        let (snapshot, unavailable_hosts) = if editing {
                            (snapshot, 0)
                        } else {
                            crate::hive_inventory::refresh_catalog(snapshot).await
                        };
                        Ok(Ok((snapshot, unavailable_hosts)))
                    })
                });
            handle.update(move |state, _| {
                let view = &mut state.fleet.inventory_view;
                view.busy = false;
                match result {
                    Ok(Ok((snapshot, unavailable_hosts))) => {
                        view.inventory = snapshot.inventory;
                        view.revision = snapshot.revision;
                        view.load_error = false;
                        view.scope_error = match unavailable_hosts {
                            0 => String::new(),
                            1 => "Containers could not be loaded from one app server.".into(),
                            count => format!("Containers could not be loaded from {count} app servers."),
                        };
                        if editing && view.editor.as_ref().map(|e| e.id) == editor_id {
                            view.editor = None;
                        }
                        crate::new_research::reconcile_compute_selections(state);
                    }
                    Ok(Err(source)) => {
                        view.scope_error.clear();
                        if let Some(current) = view.editor.as_mut().filter(|item| Some(item.id) == editor_id)
                            && let Draft::Container { dockerfile, .. } = &mut current.value
                        {
                            dockerfile.text = source.clone();
                            current.generated_source = Some(source);
                            current.error.clear();
                            current.notice = "Dockerfile repaired and built successfully. Review the updated source, then approve and save.".into();
                        }
                    }
                    Err((message, source)) => {
                        view.load_error = !editing;
                        view.scope_error = message.clone();
                        if let Some(editor) = &mut view.editor {
                            if let Some(source) = source
                                && let Draft::Container { dockerfile, .. } = &mut editor.value
                            {
                                dockerfile.text = source.clone();
                                editor.generated_source = Some(source);
                            }
                            editor.error = message;
                        }
                    }
                }
            });
        });
    }

    fn mutation(&self, edit: Edit) -> beale_contracts::compute::Mutation {
        beale_contracts::compute::Mutation {
            expected_revision: self
                .editor
                .as_ref()
                .map_or(self.revision, |editor| editor.revision),
            edit,
        }
    }

    pub(crate) fn is_editing(&self) -> bool {
        self.editor.is_some()
    }

    pub(crate) fn start_cluster(&mut self, id: Option<Uuid>) {
        if self.busy {
            return;
        }
        let existing = id.and_then(|id| self.inventory.clusters.iter().find(|item| item.id == id));
        let members = existing.map_or_else(Vec::new, |item| item.members.clone());
        self.editor = Some(Editor::new(
            self.revision,
            id,
            existing.map_or("", |item| &item.name),
            Draft::Cluster {
                members,
                scope: existing
                    .map_or_else(WorkspaceScope::default, |item| item.workspace_scope.clone()),
            },
        ));
    }

    pub(crate) fn start_container(&mut self, id: Option<Uuid>) {
        if self.busy {
            return;
        }
        let existing =
            id.and_then(|id| self.inventory.containers.iter().find(|item| item.id == id));
        let engine = existing.map_or(ContainerEngine::default(), |item| item.engine);
        let image_preset = existing.map_or(ContainerImage::choices(engine)[0], |item| {
            if item.dockerfile.is_some() {
                ContainerImage::Dockerfile
            } else {
                ContainerImage::from_reference(engine, &item.image)
            }
        });
        let value = Draft::Container {
            engine,
            image_preset,
            host: existing.map_or_else(|| LOCAL_HOST.to_owned(), |item| item.host.clone()),
            image: Box::new(TextEdit::new(
                existing.map_or("", |item| item.image.as_str()),
            )),
            dockerfile: Box::new(TextEdit::new(
                existing
                    .and_then(|item| item.dockerfile.as_deref())
                    .unwrap_or(""),
            )),
            dockerfile_instructions: Box::new(TextEdit::new("")),
            max_concurrent_agents: Box::new(TextEdit::new(
                existing
                    .map_or(1, |item| item.max_concurrent_agents)
                    .to_string(),
            )),
            allow_auto_scaling: existing.is_some_and(|item| item.allow_auto_scaling),
        };
        self.editor = Some(Editor::new(
            self.revision,
            id,
            existing.map_or("", |item| &item.name),
            value,
        ));
    }

    fn commit(&mut self, edit: Edit, _error_message: &'static str) {
        let mut candidate = self.inventory.clone();
        if let Err(error) = candidate
            .apply(edit.clone())
            .and_then(|()| candidate.validate())
        {
            if let Some(editor) = &mut self.editor {
                editor.error = error.to_string();
            }
            return;
        }
        self.request(Some(edit));
    }
}

impl Editor {
    fn generated_instructions(&self) -> Option<String> {
        let Draft::Container {
            dockerfile,
            dockerfile_instructions,
            ..
        } = &self.value
        else {
            return None;
        };
        (self.generated_source.as_deref() == Some(dockerfile.text.trim())
            && self.generated_prompt.as_deref() == Some(dockerfile_instructions.text.trim())
            && !dockerfile_instructions.text.trim().is_empty())
        .then(|| dockerfile_instructions.text.trim().to_owned())
    }

    fn append_draft_event(&mut self, event: beale_contracts::compute::DockerfileDraftEvent) {
        use beale_contracts::compute::DockerfileDraftEvent;
        match event {
            DockerfileDraftEvent::ReasoningDelta {
                text,
                output_index,
                summary_index,
            } => {
                if let Some(DockerfileDraftEvent::ReasoningDelta {
                    text: last,
                    output_index: prior_output,
                    summary_index: prior_summary,
                }) = self.draft_transcript.last_mut()
                    && *prior_output == output_index
                    && *prior_summary == summary_index
                {
                    last.push_str(&text);
                } else {
                    self.draft_transcript
                        .push(DockerfileDraftEvent::ReasoningDelta {
                            text,
                            output_index,
                            summary_index,
                        });
                }
            }
            DockerfileDraftEvent::DraftDelta { text } => {
                if let Some(DockerfileDraftEvent::DraftDelta { text: last }) =
                    self.draft_transcript.last_mut()
                {
                    last.push_str(&text);
                } else {
                    self.draft_transcript
                        .push(DockerfileDraftEvent::DraftDelta { text });
                }
            }
            DockerfileDraftEvent::Progress { text } => self
                .draft_transcript
                .push(DockerfileDraftEvent::Progress { text }),
            DockerfileDraftEvent::Completed { .. } | DockerfileDraftEvent::Failed { .. } => return,
        }
        while self.draft_transcript.len() > 128
            || self
                .draft_transcript
                .iter()
                .map(|event| match event {
                    DockerfileDraftEvent::Progress { text }
                    | DockerfileDraftEvent::ReasoningDelta { text, .. }
                    | DockerfileDraftEvent::DraftDelta { text } => text.len(),
                    _ => 0,
                })
                .sum::<usize>()
                > 48_000
        {
            self.draft_transcript.remove(0);
        }
    }

    fn new(revision: u64, id: Option<Uuid>, name: &str, value: Draft) -> Self {
        Self {
            revision,
            id: id.unwrap_or_else(Uuid::new_v4),
            existing: id.is_some(),
            name: TextEdit::new(name),
            value,
            error: String::new(),
            notice: String::new(),
            confirm_remove: false,
            drafting: false,
            draft_request_id: None,
            draft_cancel: None,
            draft_transcript: Vec::new(),
            generated_source: None,
            generated_prompt: None,
        }
    }

    fn save(&self) -> Result<Edit, &'static str> {
        let name = self.name.text.trim().to_owned();
        Ok(match &self.value {
            Draft::Cluster { members, scope } => Edit::SaveCluster(Cluster {
                workspace_scope: scope.clone(),
                id: self.id,
                name,
                members: members.clone(),
            }),
            Draft::Container {
                engine,
                host,
                image,
                dockerfile,
                dockerfile_instructions: _,
                image_preset,
                allow_auto_scaling,
                max_concurrent_agents,
            } => Edit::SaveContainer(Container {
                id: self.id,
                name,
                engine: *engine,
                host: host.clone(),
                hosts: Vec::new(),
                image: if *image_preset == ContainerImage::Dockerfile {
                    beale_contracts::compute::dockerfile_image(self.id, dockerfile.text.trim())
                } else {
                    image_preset
                        .reference(*engine)
                        .unwrap_or(image.text.trim())
                        .to_owned()
                },
                dockerfile: (*image_preset == ContainerImage::Dockerfile)
                    .then(|| dockerfile.text.trim().to_owned()),
                allow_auto_scaling: *allow_auto_scaling,
                max_concurrent_agents: parse_max_concurrent_agents(max_concurrent_agents)?,
            }),
        })
    }
}

fn editor(state: &mut State) -> &mut Editor {
    state
        .fleet
        .inventory_view
        .editor
        .as_mut()
        .expect("open Hive inventory editor")
}

pub(crate) fn close(state: &mut State) {
    cancel_dockerfile_draft(state);
    if matches!(
        state.selection_menu,
        Some(SelectionMenu::ClusterMembers(_) | SelectionMenu::Container(_))
    ) {
        state.selection_menu = None;
    }
    state.fleet.inventory_view.editor = None;
}

pub(crate) fn cancel_dockerfile_draft(state: &mut State) {
    if let Some(current) = state.fleet.inventory_view.editor.as_mut() {
        if let Some(cancel) = current.draft_cancel.take() {
            let _ = cancel.send(());
        }
        current.draft_request_id = None;
        current.drafting = false;
        current.draft_transcript.clear();
    }
}

pub(crate) fn render_draft_progress(
    state: &State,
    theme: ThemeStyle<'_>,
    cx: &mut Cx<State>,
) -> Option<El> {
    use crate::new_research::{transcript_message_compact, transcript_reasoning};
    use crate::quick_chat::{composer_shell, import_status, panel_base, panel_body, panel_header};
    use beale_contracts::compute::DockerfileDraftEvent;
    let current = state
        .fleet
        .inventory_view
        .editor
        .as_ref()
        .filter(|item| item.drafting)?;
    let Draft::Container {
        dockerfile_instructions,
        ..
    } = &current.value
    else {
        return None;
    };
    let heading = text("Preparing Dockerfile")
        .font(ui_font(13.0, 550.0))
        .color(theme.color(theme.palette().text));
    let close = el()
        .key("dockerfile-draft-chat-close")
        .role("button")
        .label("Cancel Dockerfile generation")
        .size(27.0, 27.0)
        .radius(8.0)
        .center()
        .hover(theme.color(theme.palette().border))
        .on_press(cancel_dockerfile_draft)
        .child(icon(&CLOSE, 15.0).color(theme.color(theme.palette().muted)));
    let header = panel_header(theme, heading, Some(close), "dockerfile-draft-chat-ribbon");
    let window_height = cx.layout_size("app-surface").map_or(720.0, |size| size[1]);
    let body_height = (window_height - 155.0).clamp(150.0, 350.0);
    let mut content = col()
        .key("dockerfile-draft-chat-content-list")
        .w_full()
        .gap(16.0)
        .px(14.0)
        .py(14.0)
        .child(transcript_message_compact(
            "dockerfile-draft-chat-request".into(),
            dockerfile_instructions.text.clone(),
            true,
            false,
            theme,
        ));
    if current.draft_transcript.is_empty() {
        content = content.child(import_status(
            "Connecting to the model…",
            "dockerfile-draft-chat-connecting",
            theme,
        ));
    }
    for (index, event) in current.draft_transcript.iter().enumerate() {
        let key = format!("dockerfile-draft-entry-{index}");
        content = content.child(match event {
            DockerfileDraftEvent::Progress { text } => import_status(text, key, theme),
            DockerfileDraftEvent::ReasoningDelta { text, .. } => {
                transcript_reasoning(text.clone(), key, true, theme)
            }
            DockerfileDraftEvent::DraftDelta { text: draft_text } => col()
                .key(key)
                .w_full()
                .gap(6.0)
                .child(
                    text("Dockerfile draft")
                        .font(ui_font(12.5, 550.0))
                        .color(theme.color("#969696")),
                )
                .child(
                    text(draft_text.clone())
                        .font(ui_font(12.5, 400.0))
                        .color(theme.color(theme.palette().text))
                        .wrap(),
                ),
            _ => el(),
        });
    }
    content = content.child(import_status(
        "Working…",
        "dockerfile-draft-chat-working",
        theme,
    ));
    Some(
        panel_base(
            theme,
            "dockerfile-draft-chat",
            "Preparing Dockerfile",
            header,
        )
        .modal(false, cancel_dockerfile_draft)
        .focus_return("hive-container-dockerfile-generate")
        .child(col().w_full().px(20.0).child(panel_body(
            theme,
            content,
            body_height,
            "dockerfile-draft-chat",
        )))
        .child(
            composer_shell(theme, "dockerfile-draft-chat-composer").child(
                text("Preparing editable Dockerfile…")
                    .font(ui_font(13.5, 400.0))
                    .color(theme.color(theme.palette().muted)),
            ),
        ),
    )
}

fn save(state: &mut State) {
    let edit = match editor(state).save() {
        Ok(edit) => edit,
        Err(message) => {
            editor(state).error = message.to_owned();
            return;
        }
    };
    state
        .fleet
        .inventory_view
        .commit(edit, "Could not save Hive inventory.");
}

fn draft_dockerfile(state: &mut State) {
    let current = editor(state);
    if current.drafting {
        return;
    }
    let Draft::Container {
        dockerfile_instructions,
        dockerfile,
        ..
    } = &current.value
    else {
        return;
    };
    let instructions = dockerfile_instructions.text.trim().to_owned();
    if instructions.is_empty()
        || instructions.len() > beale_contracts::compute::MAX_DOCKERFILE_INSTRUCTIONS_BYTES
    {
        current.error = "Describe the tools and runtime this container needs (up to 8 KiB).".into();
        return;
    }
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    let id = current.id;
    let request_id = Uuid::new_v4();
    let previous_source = dockerfile.text.clone();
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    current.drafting = true;
    current.draft_request_id = Some(request_id);
    current.draft_cancel = Some(cancel_tx);
    current.draft_transcript.clear();
    current.error.clear();
    current.notice.clear();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not initialize Dockerfile drafting.".to_owned())
            .and_then(|runtime| {
                runtime.block_on(crate::hive_inventory::draft_dockerfile_stream(
                    instructions.clone(),
                    cancel_rx,
                    |event| {
                        let handle = handle.clone();
                        handle.update(move |state, _| {
                            if let Some(current) = state.fleet.inventory_view.editor.as_mut()
                                && current.id == id
                                && current.draft_request_id == Some(request_id)
                            {
                                current.append_draft_event(event);
                            }
                        });
                    },
                ))
            });
        handle.update(move |state, _| {
            let Some(current) = state
                .fleet
                .inventory_view
                .editor
                .as_mut()
                .filter(|item| item.id == id && item.draft_request_id == Some(request_id))
            else {
                return;
            };
            current.drafting = false;
            current.draft_request_id = None;
            current.draft_cancel = None;
            current.draft_transcript.clear();
            let Draft::Container {
                dockerfile,
                dockerfile_instructions,
                image_preset,
                ..
            } = &mut current.value
            else {
                return;
            };
            if *image_preset != ContainerImage::Dockerfile
                || dockerfile_instructions.text.trim() != instructions
                || dockerfile.text != previous_source
            {
                return;
            }
            match result {
                Ok(source) => {
                    dockerfile.text = source.clone();
                    current.generated_source = Some(source);
                    current.generated_prompt = Some(instructions);
                }
                Err(message) => current.error = message,
            }
        });
    });
}

fn remove(state: &mut State) {
    let draft = editor(state);
    if !draft.confirm_remove {
        draft.confirm_remove = true;
        return;
    }
    let edit = match draft.value {
        Draft::Cluster { .. } => Edit::RemoveCluster(draft.id),
        Draft::Container { .. } => Edit::RemoveContainer(draft.id),
    };
    state
        .fleet
        .inventory_view
        .commit(edit, "Could not remove the inventory entry.");
}

fn note(value: impl Into<String>, theme: ThemeStyle<'_>) -> El {
    text(value.into())
        .font(ui_font(13.0, 400.0))
        .color(theme.color("#969696"))
        .wrap()
}

pub(crate) fn load_error(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    state
        .fleet
        .inventory_view
        .load_error
        .then(|| note("Could not load saved Hive inventory.", theme))
}

pub(crate) fn inventory_notice(state: &State, theme: ThemeStyle<'_>) -> Option<El> {
    let message = &state.fleet.inventory_view.scope_error;
    (!message.is_empty()).then(|| note(message, theme))
}

fn cluster_card(
    mark: &'static Icon,
    name: &str,
    members: usize,
    resources: Option<beale_contracts::v1::FleetSystemResources>,
    edit: Option<El>,
    theme: ThemeStyle<'_>,
) -> El {
    let mut header = row()
        .w_full()
        .min_h(40.0)
        .center_y()
        .gap(10.0)
        .child(
            el().size(40.0, 40.0)
                .center()
                .child(icon(mark, 28.0).color(theme.color("#c8c8c8"))),
        )
        .child(
            text(name)
                .grow(1.0)
                .min_w(0.0)
                .fade_truncate()
                .help_when_truncated(name)
                .font(ui_font(16.0, 600.0))
                .color(theme.color("#f2f2f2")),
        );
    if let Some(edit) = edit {
        header = header.child(edit);
    }
    col()
        .w_full()
        .min_w(0.0)
        .min_h(145.0)
        .px(12.0)
        .pt(16.0)
        .pb(14.0)
        .radius(crate::design::CARD_RADIUS)
        .continuous_corners()
        .border(1.0, theme.color("#2a2a2a"))
        .child(header)
        .child(
            stat_block(
                [stat_row("Members", members.to_string(), theme)]
                    .into_iter()
                    .chain(resource_rows(resources.as_ref(), theme)),
                theme,
                true,
            )
            .grow(1.0),
        )
}

pub(crate) fn cluster_scope_key(id: Uuid) -> String {
    format!("hive-cluster-scope-{id}")
}

pub(crate) fn cluster_scope(state: &State, id: Uuid) -> Option<&WorkspaceScope> {
    state
        .fleet
        .inventory_view
        .inventory
        .clusters
        .iter()
        .find(|item| item.id == id)
        .map(|item| &item.workspace_scope)
}

pub(crate) fn cluster_workspace_items(state: &State, id: Uuid) -> Vec<MenuItem> {
    let Some(scope) = cluster_scope(state, id) else {
        return Vec::new();
    };
    std::iter::once(MenuItem {
        value: String::new(),
        label: "All Workspaces".into(),
        detail: None,
        selected: scope.all_workspaces,
    })
    .chain(state.workspaces.iter().map(|workspace| MenuItem {
        value: workspace.id.clone(),
        label: workspace.name.clone(),
        detail: None,
        selected: scope.workspace_ids.contains(&workspace.id),
    }))
    .collect()
}

fn next_cluster_scope(state: &State, id: Uuid, value: &str) -> Option<WorkspaceScope> {
    let scope = cluster_scope(state, id)?;
    if value.is_empty() {
        return Some(WorkspaceScope::default());
    }
    if !state
        .workspaces
        .iter()
        .any(|workspace| workspace.id == value)
    {
        return None;
    }
    let mut next = scope.clone();
    next.all_workspaces = false;
    if let Some(index) = next.workspace_ids.iter().position(|id| id == value) {
        next.workspace_ids.remove(index);
    } else {
        next.workspace_ids.push(value.to_owned());
    }
    Some(next)
}

pub(crate) fn select_cluster_workspace_scope(state: &mut State, id: Uuid, value: &str) {
    let Some(scope) = next_cluster_scope(state, id, value) else {
        return;
    };
    state
        .fleet
        .inventory_view
        .request(Some(Edit::SetClusterWorkspaceScope { id, scope }));
}

fn cluster_workspace_footer(
    state: &State,
    id: Uuid,
    scope: &WorkspaceScope,
    theme: ThemeStyle<'_>,
) -> El {
    let menu = SelectionMenu::ClusterWorkspaces { id };
    row().w_full().mt(12.0).center_y().child(
        workspace_scope_button(
            workspace_scope_label(state, scope.all_workspaces, &scope.workspace_ids),
            state.selection_menu == Some(menu),
            move |state| toggle_selection_menu(state, menu),
            theme,
        )
        .key(cluster_scope_key(id))
        .min_w(0.0)
        .shrink(),
    )
}

pub(crate) fn clusters(state: &State, theme: ThemeStyle<'_>, columns: usize) -> Vec<El> {
    let button = crate::workspace_view::header_add_button(
        "hive-add-cluster",
        "Add Cluster",
        "Add a cluster",
        crate::design::segmented_tab_width("Add Cluster", true),
        theme,
        |s: &mut State| s.fleet.inventory_view.start_cluster(None),
        true,
    );
    let header = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(crate::tab_view_title("Clusters", theme))
        .child(button);
    let inventory = &state.fleet.inventory_view.inventory;
    let mut cards = row()
        .w_full()
        .mt(6.0)
        .gaps(16.0, 16.0)
        .equal_columns(columns)
        .child(
            cluster_card(
                &FLEET,
                LOCAL_ONLY,
                1,
                state.fleet.cluster_resources([LOCAL_HOST]),
                None,
                theme,
            )
            .key("hive-cluster-local")
            .child(
                row().w_full().mt(12.0).h(26.0).px(8.0).center_y().child(
                    text("All Workspaces")
                        .key("hive-cluster-local-all-workspaces")
                        .font(ui_font(13.0, 400.0))
                        .color(theme.color("#b8b8b8")),
                ),
            ),
        );
    for cluster in &inventory.clusters {
        let id = cluster.id;
        let edit = icon_action_button(
            format!("hive-cluster-edit-{id}"),
            format!("Edit {}", cluster.name),
            &PEN,
            theme,
        )
        .on_press(move |s: &mut State| s.fleet.inventory_view.start_cluster(Some(id)));
        cards = cards.child(
            cluster_card(
                &WORKSPACE_SURFACES,
                &cluster.name,
                cluster.members.len(),
                state
                    .fleet
                    .cluster_resources(cluster.members.iter().filter_map(
                        |member| match &member.id {
                            MemberId::Server { id } => Some(id.as_str()),
                            _ => None,
                        },
                    )),
                Some(edit),
                theme,
            )
            .key(format!("hive-cluster-{id}"))
            .child(cluster_workspace_footer(
                state,
                id,
                &cluster.workspace_scope,
                theme,
            )),
        );
    }
    let mut content = vec![header];
    content.extend(load_error(state, theme));
    content.extend(inventory_notice(state, theme));
    content.push(cards);
    content
}

pub(crate) fn cluster_member_items(state: &State, field: ClusterMemberField) -> Vec<MenuItem> {
    let Some(Editor {
        value: Draft::Cluster {
            members: selected, ..
        },
        ..
    }) = state.fleet.inventory_view.editor.as_ref()
    else {
        return Vec::new();
    };
    let mut members = state.fleet.inventory_members();
    for member in selected.iter().filter(|member| field.includes(&member.id)) {
        if !members.iter().any(|item| item.id == member.id) {
            members.push(Member {
                id: member.id.clone(),
                label: format!("{} (unavailable)", member.label),
            });
        }
    }
    members
        .into_iter()
        .filter(|member| field.includes(&member.id))
        .filter_map(|member| {
            Some(MenuItem {
                value: serde_json::to_string(&member.id).ok()?,
                label: member.label,
                detail: None,
                selected: selected.iter().any(|item| item.id == member.id),
            })
        })
        .collect()
}

pub(crate) fn toggle_cluster_member(state: &mut State, value: &str) {
    let Ok(id) = serde_json::from_str::<MemberId>(value) else {
        return;
    };
    let member = state
        .fleet
        .inventory_members()
        .into_iter()
        .find(|item| item.id == id);
    let Draft::Cluster {
        members: selected, ..
    } = &mut editor(state).value
    else {
        return;
    };
    if let Some(index) = selected.iter().position(|item| item.id == id) {
        selected.remove(index);
    } else if let Some(member) = member {
        selected.push(member);
    }
}

pub(crate) fn container_menu_items(state: &State, field: ContainerField) -> Vec<MenuItem> {
    let Some(Editor {
        value:
            Draft::Container {
                engine,
                host,
                image_preset,
                ..
            },
        ..
    }) = state.fleet.inventory_view.editor.as_ref()
    else {
        return Vec::new();
    };
    match field {
        ContainerField::Engine => ContainerEngine::ALL
            .into_iter()
            .map(|option| MenuItem {
                value: option.label().to_owned(),
                label: option.label().to_owned(),
                detail: None,
                selected: option == *engine,
            })
            .collect(),
        ContainerField::Image => ContainerImage::choices(*engine)
            .iter()
            .map(|preset| MenuItem {
                value: preset.label().to_owned(),
                label: preset.label().to_owned(),
                detail: preset.reference(*engine).map(str::to_owned),
                selected: preset == image_preset,
            })
            .collect(),
        ContainerField::Host => state
            .fleet
            .inventory_members()
            .into_iter()
            .filter_map(|member| {
                let MemberId::Server { id } = member.id else {
                    return None;
                };
                Some(MenuItem {
                    selected: host == &id,
                    value: id,
                    label: member.label,
                    detail: None,
                })
            })
            .collect(),
    }
}

pub(crate) fn select_container_field(state: &mut State, field: ContainerField, value: String) {
    let id = editor(state).id;
    let Draft::Container {
        engine,
        host,
        image,
        dockerfile,
        image_preset,
        ..
    } = &mut editor(state).value
    else {
        return;
    };
    match field {
        ContainerField::Engine => {
            if let Some(option) = ContainerEngine::ALL
                .into_iter()
                .find(|option| option.label() == value)
            {
                *engine = option;
            }
        }
        ContainerField::Image => {
            if let Some(option) = ContainerImage::choices(*engine)
                .iter()
                .find(|option| option.label() == value)
            {
                if *image_preset == ContainerImage::Dockerfile
                    && *option == ContainerImage::Other
                    && image.text
                        == beale_contracts::compute::dockerfile_image(id, dockerfile.text.trim())
                {
                    image.text.clear();
                }
                *image_preset = *option;
            }
        }
        ContainerField::Host => {
            *host = value;
        }
    }
}

fn container_selector(
    state: &State,
    field: ContainerField,
    value: &str,
    theme: ThemeStyle<'_>,
) -> El {
    let menu = SelectionMenu::Container(field);
    selection_button(
        value,
        state.selection_menu == Some(menu),
        move |state| toggle_selection_menu(state, menu),
        theme,
    )
    .key(field.key())
    .role("button")
    .label(format!("{}: {value}", field.label()))
}

pub(crate) fn dialog(state: &State, theme: ThemeStyle<'_>) -> [El; 2] {
    let draft = state
        .fleet
        .inventory_view
        .editor
        .as_ref()
        .expect("open Hive inventory editor");
    let (rows, title, focus) = match &draft.value {
        Draft::Cluster {
            members: selected, ..
        } => {
            let mut rows = vec![row_with_control(
                "Name",
                "The name shown in Clusters.",
                field(
                    &draft.name,
                    "hive-inventory-name",
                    "Name",
                    "Cluster name",
                    theme,
                    |s| &mut editor(s).name,
                )
                .label("Name"),
                theme,
            )];
            let available = state.fleet.inventory_members();
            rows.extend(ClusterMemberField::ALL.map(|field| {
                let count = selected
                    .iter()
                    .filter(|member| field.includes(&member.id))
                    .count();
                let control =
                    if count > 0 || available.iter().any(|member| field.includes(&member.id)) {
                        let value = if count == 0 {
                            "None selected".to_owned()
                        } else {
                            format!("{count} selected")
                        };
                        let menu = SelectionMenu::ClusterMembers(field);
                        let label = format!("{}: {value}", field.label());
                        selection_button(
                            value,
                            state.selection_menu == Some(menu),
                            move |s| toggle_selection_menu(s, menu),
                            theme,
                        )
                        .role("button")
                        .label(label)
                    } else {
                        note("None available", theme)
                    }
                    .key(field.key());
                row_with_control(field.label(), field.description(), control, theme)
            }));
            (
                rows,
                if draft.existing {
                    "Edit Cluster"
                } else {
                    "Add Cluster"
                },
                "hive-add-cluster",
            )
        }
        Draft::Container {
            engine,
            host,
            image,
            dockerfile,
            dockerfile_instructions,
            image_preset,
            max_concurrent_agents,
            allow_auto_scaling,
        } => {
            let mut rows = vec![
                row_with_control(
                    "Name",
                    "The name shown in Virtualization.",
                    field(
                        &draft.name,
                        "hive-inventory-name",
                        "Name",
                        "Container name",
                        theme,
                        |s| &mut editor(s).name,
                    )
                    .label("Name"),
                    theme,
                ),
                row_with_control(
                    ContainerField::Engine.label(),
                    "The software that manages the container.",
                    container_selector(state, ContainerField::Engine, engine.label(), theme),
                    theme,
                ),
                row_with_control(
                    ContainerField::Image.label(),
                    "Choose an existing image, or Dockerfile to build one on this container's app server.",
                    container_selector(state, ContainerField::Image, image_preset.label(), theme),
                    theme,
                ),
                row_with_control(
                    ContainerField::Host.label(),
                    "Choose the app server that owns and runs this container.",
                    container_selector(
                        state,
                        ContainerField::Host,
                        state.fleet.container_host_name(host),
                        theme,
                    ),
                    theme,
                ),
                max_concurrent_agents_field(
                    max_concurrent_agents,
                    "hive-container-max-concurrent-agents",
                    theme,
                    |state| {
                        let Draft::Container {
                            max_concurrent_agents,
                            ..
                        } = &mut editor(state).value
                        else {
                            unreachable!()
                        };
                        max_concurrent_agents
                    },
                ),
                row_with_control(
                    "Allow Auto-Scaling",
                    "Save this preference with the container’s inventory record.",
                    checkbox(
                        "hive-container-auto-scaling",
                        "Allow Auto-Scaling",
                        *allow_auto_scaling,
                        theme,
                    )
                    .on_press(|state: &mut State| {
                        if let Draft::Container {
                            allow_auto_scaling, ..
                        } = &mut editor(state).value
                        {
                            *allow_auto_scaling = !*allow_auto_scaling;
                        }
                    }),
                    theme,
                ),
            ];
            if *image_preset == ContainerImage::Other {
                rows.insert(
                    3,
                    row_with_control(
                        "Image Name",
                        "Container image name with an optional tag or digest.",
                        field(
                            image,
                            "hive-container-image-name",
                            "Image name",
                            "Image name",
                            theme,
                            |state| {
                                let Draft::Container { image, .. } = &mut editor(state).value
                                else {
                                    unreachable!()
                                };
                                image
                            },
                        )
                        .label("Image Name"),
                        theme,
                    ),
                );
            }
            if *image_preset == ContainerImage::Dockerfile {
                rows.insert(3, row_with_control(
                    "Instructions",
                    "Describe the software to include. The default model drafts a Dockerfile for your review.",
                    el().w_full().h(90.0).clip_rounded(8.0)
                        .fill(theme.color("#282828"))
                        .scroll(ScrollSpec { stick_bottom: false })
                        .child(text_input(dockerfile_instructions, ui_font(14.0, 400.0))
                            .key("hive-container-dockerfile-instructions")
                            .label("Dockerfile instructions")
                            .w_full().padding(10.0)
                            .on_edit(|state: &mut State| {
                                let Draft::Container { dockerfile_instructions, .. } = &mut editor(state).value else { unreachable!() };
                                dockerfile_instructions
                            })),
                    theme,
                ));
                rows.insert(
                    4,
                    row_with_control(
                        "Draft",
                        "Generate a candidate. You can edit it before approving and saving.",
                        form_button(
                            if draft.drafting {
                                "Drafting..."
                            } else {
                                "Generate Dockerfile"
                            },
                            theme,
                        )
                        .key("hive-container-dockerfile-generate")
                        .disabled(draft.drafting)
                        .on_press(draft_dockerfile),
                        theme,
                    ),
                );
                rows.insert(5, row_with_control(
                    "Dockerfile",
                    "Builds on the chosen app server before saving. No local files are included in the build context; multi-stage COPY --from works.",
                    el().w_full().h(220.0).clip_rounded(8.0)
                        .fill(theme.color("#282828"))
                        .scroll(ScrollSpec { stick_bottom: false })
                        .child(text_input(dockerfile, ui_font(13.0, 400.0))
                            .key("hive-container-dockerfile")
                            .label("Dockerfile")
                            .w_full().padding(10.0)
                            .on_edit(|state: &mut State| {
                                let Draft::Container { dockerfile, .. } = &mut editor(state).value else { unreachable!() };
                                dockerfile
                            })),
                    theme,
                ));
                rows.insert(6, row_with_control(
                    "Local file",
                    "Load a Dockerfile from this computer into the editable draft. Its contents are saved with the container definition.",
                    form_button("Load Dockerfile", theme)
                        .key("hive-container-dockerfile-load")
                        .on_press(|state: &mut State, tx: &mut Tx| {
                            let id = state.fleet.inventory_view.editor.as_ref().map(|item| item.id);
                            tx.open_file(FileDialogOptions { title: "Choose Dockerfile".into(), ..Default::default() }, move |state: &mut State, result, _| {
                                let Some(current) = state.fleet.inventory_view.editor.as_mut().filter(|item| Some(item.id) == id) else { return; };
                                let Draft::Container { dockerfile, image_preset, .. } = &mut current.value else { return; };
                                if *image_preset != ContainerImage::Dockerfile { return; }
                                match result {
                                    Ok(Some(path)) => {
                                        let source = std::fs::metadata(&path)
                                            .ok().filter(|meta| meta.is_file() && meta.len() <= beale_contracts::compute::MAX_DOCKERFILE_BYTES as u64)
                                            .and_then(|_| std::fs::read_to_string(&path).ok());
                                        match source {
                                            Some(source) => { dockerfile.text = source; current.error.clear(); },
                                            None => current.error = "Could not read a UTF-8 Dockerfile of up to 32 KiB.".into(),
                                        }
                                    }
                                    Ok(None) => {},
                                    Err(_) => current.error = "Could not open the file picker.".into(),
                                }
                            });
                        }),
                    theme,
                ));
            }

            (
                rows,
                if draft.existing {
                    "Edit Container"
                } else {
                    "Add Container"
                },
                "hive-add-container",
            )
        }
    };
    let mut body = col()
        .disabled(state.fleet.inventory_view.busy)
        .w_full()
        .gap(12.0)
        .child(settings_form_card(rows, theme));
    if !draft.error.is_empty() {
        body = body.child(
            text(draft.error.clone())
                .color(theme.color("#e07676"))
                .wrap(),
        );
    }
    if !draft.notice.is_empty() && draft.generated_instructions().is_some() {
        body = body.child(
            text(draft.notice.clone())
                .color(theme.color("#a0a0a0"))
                .wrap(),
        );
    }
    let mut actions = row().w_full().gap(8.0);
    if draft.existing {
        actions = actions.child(
            modal_dialog::footer_button(
                if draft.confirm_remove {
                    "Confirm Remove"
                } else {
                    "Remove"
                },
                theme,
            )
            .disabled(state.fleet.inventory_view.busy)
            .on_press(remove),
        );
    }
    actions = actions
        .child(el().grow(1.0))
        .child(modal_dialog::footer_button("Cancel", theme).on_press(close))
        .child(
            modal_dialog::footer_button(
                if state.fleet.inventory_view.busy
                    && matches!(
                        &draft.value,
                        Draft::Container {
                            image_preset: ContainerImage::Dockerfile,
                            ..
                        }
                    )
                {
                    "Testing Dockerfile..."
                } else if matches!(
                    &draft.value,
                    Draft::Container {
                        image_preset: ContainerImage::Dockerfile,
                        ..
                    }
                ) {
                    "Approve Dockerfile & Save"
                } else {
                    "Save"
                },
                theme,
            )
            .key("hive-inventory-save")
            .disabled(state.fleet.inventory_view.busy || draft.drafting)
            .on_press(save),
        );
    modal_dialog::render(
        modal_dialog::DialogSpec {
            key: "hive-inventory-dialog",
            title,
            width: 640.0,
            focus_return: focus,
        },
        body,
        actions,
        theme,
        close,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{view, visual_preview};
    use rune::{Env, Runtime};

    #[test]
    fn refreshing_inventory_does_not_rebase_an_open_editor() {
        let mut view = InventoryView {
            revision: 3,
            ..Default::default()
        };
        view.start_container(None);
        let id = view.editor.as_ref().unwrap().id;
        view.revision = 4;
        assert_eq!(
            view.mutation(Edit::RemoveContainer(id)).expected_revision,
            3
        );
        view.editor = None;
        assert_eq!(
            view.mutation(Edit::RemoveContainer(id)).expected_revision,
            4
        );
    }

    #[test]
    fn container_editor_selects_one_app_server() {
        let mut state = visual_preview::fixture("containers");
        state.fleet.inventory_view.start_container(None);
        select_container_field(&mut state, ContainerField::Host, "server-example".into());
        let Draft::Container { host, .. } = &editor(&mut state).value else {
            panic!("container draft")
        };
        assert_eq!(host, "server-example");
        let Ok(Edit::SaveContainer(container)) = editor(&mut state).save() else {
            panic!("container edit")
        };
        assert_eq!(container.host_ids(), ["server-example"]);
        select_container_field(&mut state, ContainerField::Host, LOCAL_HOST.into());
        let Ok(Edit::SaveContainer(container)) = editor(&mut state).save() else {
            panic!("container edit")
        };
        assert_eq!(container.host_ids(), [LOCAL_HOST]);
    }

    #[test]
    fn cluster_editor_shows_members_directly_after_name() {
        let mut state = visual_preview::fixture("clusters");
        state.fleet.inventory_view.start_cluster(None);
        let mut runtime = Runtime::new(state, view, (840.0, 720.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (_, name_y) = runtime.find("hive-inventory-name").unwrap();
        let (_, members_y) = runtime
            .find(ClusterMemberField::InferenceServers.key())
            .unwrap();
        assert!(name_y < members_y);
        assert!(runtime.find("hive-cluster-used-for").is_none());
        assert!(matches!(
            editor(&mut runtime.state).save(),
            Ok(Edit::SaveCluster(_))
        ));
    }

    #[test]
    fn cluster_workspace_menu_toggles_and_editor_preserves_scope() {
        let mut state = visual_preview::fixture("clusters");
        let id = Uuid::new_v4();
        state.fleet.inventory_view.inventory.clusters.push(Cluster {
            id,
            name: "Example Cluster".into(),
            members: vec![Member {
                id: MemberId::Server {
                    id: LOCAL_HOST.into(),
                },
                label: "Local app server".into(),
            }],
            workspace_scope: WorkspaceScope::default(),
        });
        let workspace = state.workspaces[0].id.clone();
        let scope = next_cluster_scope(&state, id, &workspace).unwrap();
        assert!(!scope.all_workspaces);
        assert_eq!(scope.workspace_ids, std::slice::from_ref(&workspace));
        state.fleet.inventory_view.inventory.clusters[0].workspace_scope = scope.clone();
        let choices = cluster_workspace_items(&state, id);
        assert!(!choices[0].selected);
        assert!(choices[1].selected);
        assert!(next_cluster_scope(&state, id, "unknown").is_none());
        let empty = next_cluster_scope(&state, id, &workspace).unwrap();
        assert!(!empty.all_workspaces && empty.workspace_ids.is_empty());
        assert_eq!(
            next_cluster_scope(&state, id, ""),
            Some(WorkspaceScope::default())
        );
        state.fleet.inventory_view.start_cluster(Some(id));
        let Edit::SaveCluster(saved) = editor(&mut state).save().unwrap() else {
            unreachable!()
        };
        assert_eq!(saved.workspace_scope, scope);
        close(&mut state);

        let mut runtime = Runtime::new(state, view, (1000.0, 650.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (_, edit_y) = runtime.find(&format!("hive-cluster-edit-{id}")).unwrap();
        let (_, y) = runtime.find(&cluster_scope_key(id)).unwrap();
        assert!(y > edit_y);
        assert!(runtime.find("hive-cluster-scope-local").is_none());
        let (local_x, local_y) = runtime.find("hive-cluster-local-all-workspaces").unwrap();
        runtime.pointer_down(local_x, local_y);
        runtime.pointer_up(local_x, local_y);
        runtime.frame(0.5);
        assert!(runtime.state.selection_menu.is_none());
        assert!((local_y - y).abs() < 1.0);
        let (x, y) = runtime.find(&cluster_scope_key(id)).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert_eq!(
            runtime.state.selection_menu,
            Some(SelectionMenu::ClusterWorkspaces { id })
        );
        assert!(runtime.find("selection-menu-item-0").is_some());
        assert!(runtime.find("selection-menu-item-1").is_some());
        runtime.state.selection_menu = None;
        runtime.frame(2.0);
        let (x, y) = runtime.find(&format!("hive-cluster-edit-{id}")).unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(3.0);
        assert!(
            runtime
                .find(ClusterMemberField::InferenceServers.key())
                .is_some()
        );
        assert_eq!(
            runtime
                .state
                .fleet
                .inventory_view
                .editor
                .as_ref()
                .unwrap()
                .id,
            id
        );
    }

    #[test]
    fn container_auto_scaling_uses_the_saved_value_and_can_be_changed() {
        for existing in [false, true] {
            let mut state = visual_preview::fixture("containers");
            let id = state.fleet.inventory_view.inventory.containers[0].id;
            state
                .fleet
                .inventory_view
                .start_container(existing.then_some(id));
            let mut runtime = Runtime::new(state, view, (840.0, 630.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let Edit::SaveContainer(before) = editor(&mut runtime.state).save().unwrap() else {
                panic!("expected a container draft");
            };
            assert_eq!(before.allow_auto_scaling, existing);
            assert!(
                runtime
                    .find("hive-container-max-concurrent-agents")
                    .is_some()
            );
            let Draft::Container {
                max_concurrent_agents,
                ..
            } = &editor(&mut runtime.state).value
            else {
                unreachable!()
            };
            assert_eq!(max_concurrent_agents.text, "1");
            let (x, y) = runtime.find("hive-container-auto-scaling").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
            let Edit::SaveContainer(after) = editor(&mut runtime.state).save().unwrap() else {
                panic!("expected a container draft");
            };
            assert_eq!(after.allow_auto_scaling, !existing);
        }
    }

    #[test]
    fn container_editor_loads_and_saves_agent_limit() {
        let mut state = visual_preview::fixture("containers");
        let container = &mut state.fleet.inventory_view.inventory.containers[0];
        container.max_concurrent_agents = 4;
        let id = container.id;
        state.fleet.inventory_view.start_container(Some(id));
        let Draft::Container {
            max_concurrent_agents,
            ..
        } = &mut editor(&mut state).value
        else {
            unreachable!()
        };
        assert_eq!(max_concurrent_agents.text, "4");
        max_concurrent_agents.replace_text("6".to_owned());
        let Edit::SaveContainer(saved) = editor(&mut state).save().unwrap() else {
            unreachable!()
        };
        assert_eq!(saved.max_concurrent_agents, 6);
        let Draft::Container {
            max_concurrent_agents,
            ..
        } = &mut editor(&mut state).value
        else {
            unreachable!()
        };
        max_concurrent_agents.clear();
        assert!(editor(&mut state).save().is_err());
    }

    #[test]
    fn cluster_member_fields_filter_choices_and_keep_multiple_selections() {
        let mut state = visual_preview::fixture("clusters");
        for (name, host) in [
            ("Example Container A", LOCAL_HOST),
            ("Example Container B", "server-example"),
        ] {
            state
                .fleet
                .inventory_view
                .inventory
                .containers
                .push(Container {
                    id: Uuid::new_v4(),
                    name: name.to_owned(),
                    engine: ContainerEngine::Docker,
                    host: host.to_owned(),
                    hosts: Vec::new(),
                    image: "example/image".to_owned(),
                    dockerfile: None,
                    allow_auto_scaling: false,
                    max_concurrent_agents: 1,
                });
        }
        state.fleet.inventory_view.start_cluster(None);
        let field = ClusterMemberField::Containers;
        let menu = SelectionMenu::ClusterMembers(field);
        toggle_selection_menu(&mut state, menu);
        let mut runtime = Runtime::new(state, view, (840.0, 630.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        for field in ClusterMemberField::ALL {
            assert!(runtime.find(field.key()).is_some());
            let options = cluster_member_items(&runtime.state, field);
            assert!(!options.is_empty());
            assert!(
                options
                    .iter()
                    .all(|item| field.includes(&serde_json::from_str(&item.value).unwrap()))
            );
        }
        for index in [0, 1, 0] {
            let (x, y) = runtime
                .find(&format!("selection-menu-item-{index}"))
                .unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(1.0);
            assert_eq!(runtime.state.selection_menu, Some(menu));
        }
        let members = cluster_member_items(&runtime.state, field);
        assert_eq!(members.len(), 2);
        assert!(members[1].label.contains("Example Container B"));
        assert!(!members[0].selected);
        assert!(members[1].selected);
    }

    #[test]
    fn os_image_dropdown_follows_engine_and_other_reveals_image_name() {
        for engine in ContainerEngine::ALL {
            let mut state = visual_preview::fixture("containers");
            state.fleet.inventory_view.start_container(None);
            select_container_field(&mut state, ContainerField::Engine, engine.label().into());
            let choices = container_menu_items(&state, ContainerField::Image);
            assert_eq!(choices.len(), 6);
            assert_eq!(choices[4].label, "Other");
            assert_eq!(choices[5].label, "Dockerfile");
            assert!(choices.iter().all(|item| {
                [
                    "Ubuntu",
                    "Debian",
                    "Alpine Linux",
                    "Fedora",
                    "Other",
                    "Dockerfile",
                ]
                .contains(&item.label.as_str())
            }));
            let mut runtime = Runtime::new(state, view, (840.0, 800.0), Env::new(true, 1.0));
            runtime.frame(0.0);
            let (_, engine_y) = runtime.find(ContainerField::Engine.key()).unwrap();
            let (image_x, image_y) = runtime.find(ContainerField::Image.key()).unwrap();
            assert!(engine_y < image_y);
            assert!(runtime.find("hive-container-image-name").is_none());
            runtime.pointer_down(image_x, image_y);
            runtime.pointer_up(image_x, image_y);
            runtime.frame(1.0);
            let (x, y) = runtime.find("selection-menu-item-4").unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(2.0);
            assert!(runtime.find("hive-container-image-name").is_some());
            assert!(runtime.state.selection_menu.is_none());
            let Draft::Container { image, .. } = &mut editor(&mut runtime.state).value else {
                unreachable!()
            };
            image.replace_text("registry.example.test/custom/os:stable".to_owned());
            let Edit::SaveContainer(saved) = editor(&mut runtime.state).save().unwrap() else {
                unreachable!()
            };
            assert_eq!(saved.image, "registry.example.test/custom/os:stable");
            assert!(saved.engine == engine);
            let id = saved.id;
            runtime
                .state
                .fleet
                .inventory_view
                .inventory
                .containers
                .push(saved);
            runtime.state.fleet.inventory_view.start_container(Some(id));
            assert!(
                container_menu_items(&runtime.state, ContainerField::Image)
                    .get(4)
                    .unwrap()
                    .selected
            );
            let Edit::SaveContainer(reopened) = editor(&mut runtime.state).save().unwrap() else {
                unreachable!()
            };
            assert_eq!(reopened.image, "registry.example.test/custom/os:stable");
        }
    }

    #[test]
    fn dockerfile_progress_chat_streams_and_cancels_without_closing_editor() {
        use beale_contracts::compute::DockerfileDraftEvent;
        let mut state = visual_preview::fixture("containers");
        state.fleet.inventory_view.start_container(None);
        select_container_field(&mut state, ContainerField::Image, "Dockerfile".into());
        let current = editor(&mut state);
        let Draft::Container {
            dockerfile_instructions,
            ..
        } = &mut current.value
        else {
            unreachable!()
        };
        dockerfile_instructions.text = "Include Python and example tools".into();
        current.drafting = true;
        current.draft_request_id = Some(Uuid::new_v4());
        current.append_draft_event(DockerfileDraftEvent::ReasoningDelta {
            text: "Select ".into(),
            output_index: 1,
            summary_index: 2,
        });
        current.append_draft_event(DockerfileDraftEvent::ReasoningDelta {
            text: "packages".into(),
            output_index: 1,
            summary_index: 2,
        });
        current.append_draft_event(DockerfileDraftEvent::DraftDelta {
            text: "FROM example.test/base:1\n".into(),
        });
        assert_eq!(current.draft_transcript.len(), 2);
        assert!(
            matches!(&current.draft_transcript[0], DockerfileDraftEvent::ReasoningDelta { text, .. } if text == "Select packages")
        );
        let mut runtime = Runtime::new(state, view, (1000.0, 900.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(runtime.find("dockerfile-draft-chat").is_some());
        assert!(runtime.find("dockerfile-draft-chat-request").is_some());
        assert!(runtime.find("dockerfile-draft-entry-1").is_some());
        runtime.pointer_down(20.0, 20.0);
        runtime.pointer_up(20.0, 20.0);
        runtime.frame(0.5);
        assert!(editor(&mut runtime.state).drafting);
        let (x, y) = runtime.find("dockerfile-draft-chat-close").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(1.0);
        assert!(runtime.find("dockerfile-draft-chat").is_none());
        assert!(runtime.find("hive-inventory-dialog").is_some());
        assert!(!editor(&mut runtime.state).drafting);
        runtime.update(|state, _| editor(state).drafting = true);
        runtime.frame(2.0);
        assert!(runtime.find("dockerfile-draft-chat").is_some());
        runtime.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: Default::default(),
        });
        runtime.frame(3.0);
        assert!(runtime.find("dockerfile-draft-chat").is_none());
        assert!(runtime.find("hive-inventory-dialog").is_some());
        assert!(!editor(&mut runtime.state).drafting);
    }

    #[test]
    fn dockerfile_draft_is_reviewed_and_saved_as_a_local_image() {
        let mut state = visual_preview::fixture("containers");
        state.fleet.inventory_view.start_container(None);
        select_container_field(&mut state, ContainerField::Image, "Dockerfile".into());
        editor(&mut state).name.text = "Example Dockerfile container".into();
        let mut runtime = Runtime::new(state, view, (1000.0, 1100.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        assert!(
            runtime
                .find("hive-container-dockerfile-instructions")
                .is_some()
        );
        assert!(runtime.find("hive-container-dockerfile-generate").is_some());
        assert!(runtime.find("hive-container-dockerfile-load").is_some());
        assert!(runtime.find("hive-container-dockerfile").is_some());
        assert!(runtime.find("hive-inventory-save").is_some());
        let Draft::Container { dockerfile, .. } = &mut editor(&mut runtime.state).value else {
            unreachable!()
        };
        dockerfile.text = "FROM example.test/research:1\nRUN echo example".into();
        let Edit::SaveContainer(saved) = editor(&mut runtime.state).save().unwrap() else {
            unreachable!()
        };
        assert_eq!(
            saved.dockerfile.as_deref(),
            Some("FROM example.test/research:1\nRUN echo example")
        );
        assert_eq!(
            saved.image,
            beale_contracts::compute::dockerfile_image(
                saved.id,
                saved.dockerfile.as_deref().unwrap()
            )
        );
        let mut inventory = Inventory::default();
        inventory.apply(Edit::SaveContainer(saved.clone())).unwrap();
        runtime.state.fleet.inventory_view.inventory = inventory;
        runtime
            .state
            .fleet
            .inventory_view
            .start_container(Some(saved.id));
        let Edit::SaveContainer(reopened) = editor(&mut runtime.state).save().unwrap() else {
            unreachable!()
        };
        assert_eq!(reopened, saved);
        select_container_field(&mut runtime.state, ContainerField::Image, "Other".into());
        let Draft::Container { image, .. } = &editor(&mut runtime.state).value else {
            unreachable!()
        };
        assert!(image.text.is_empty());
    }

    #[test]
    fn only_unchanged_generated_dockerfiles_are_auto_repaired() {
        let mut state = visual_preview::fixture("containers");
        state.fleet.inventory_view.start_container(None);
        select_container_field(&mut state, ContainerField::Image, "Dockerfile".into());
        let current = editor(&mut state);
        let Draft::Container {
            dockerfile,
            dockerfile_instructions,
            ..
        } = &mut current.value
        else {
            unreachable!()
        };
        dockerfile.text = "FROM example.test/base:1\nRUN echo example".into();
        dockerfile_instructions.text = "Install example tools".into();
        current.generated_source = Some(dockerfile.text.clone());
        current.generated_prompt = Some(dockerfile_instructions.text.clone());
        assert_eq!(
            current.generated_instructions().as_deref(),
            Some("Install example tools")
        );
        if let Draft::Container { dockerfile, .. } = &mut current.value {
            dockerfile.text.push_str("\nRUN echo reviewed");
        }
        assert!(current.generated_instructions().is_none());
        if let Draft::Container {
            dockerfile,
            dockerfile_instructions,
            ..
        } = &mut current.value
        {
            dockerfile.text = current.generated_source.clone().unwrap();
            dockerfile_instructions.text = "Different tools".into();
        }
        assert!(current.generated_instructions().is_none());
    }

    #[test]
    fn image_presets_round_trip_and_engine_changes_preserve_custom_drafts() {
        let mut state = visual_preview::fixture("containers");
        state.fleet.inventory_view.start_container(None);
        for engine in ContainerEngine::ALL {
            select_container_field(&mut state, ContainerField::Engine, engine.label().into());
            for preset in ContainerImage::choices(engine).iter().filter(|preset| {
                !matches!(**preset, ContainerImage::Other | ContainerImage::Dockerfile)
            }) {
                select_container_field(&mut state, ContainerField::Image, preset.label().into());
                let Edit::SaveContainer(saved) = editor(&mut state).save().unwrap() else {
                    unreachable!()
                };
                assert_eq!(saved.image, preset.reference(engine).unwrap());
                assert_eq!(
                    ContainerImage::from_reference(engine, &saved.image),
                    *preset
                );
            }
        }
        select_container_field(&mut state, ContainerField::Image, "Other".into());
        let Draft::Container { image, .. } = &mut editor(&mut state).value else {
            unreachable!()
        };
        image.replace_text("docker.io/library/ubuntu:24.04".to_owned());
        select_container_field(&mut state, ContainerField::Engine, "Docker".into());
        select_container_field(&mut state, ContainerField::Image, "Fedora".into());
        select_container_field(&mut state, ContainerField::Engine, "Podman".into());
        let Edit::SaveContainer(saved) = editor(&mut state).save().unwrap() else {
            unreachable!()
        };
        assert_eq!(saved.image, "quay.io/fedora/fedora:latest");
        select_container_field(&mut state, ContainerField::Image, "Other".into());
        let Edit::SaveContainer(saved) = editor(&mut state).save().unwrap() else {
            unreachable!()
        };
        assert_eq!(saved.image, "docker.io/library/ubuntu:24.04");
        assert_eq!(
            ContainerImage::from_reference(ContainerEngine::Podman, &saved.image),
            ContainerImage::Other
        );
    }

    #[test]
    fn container_engine_uses_the_standard_selection_menu() {
        let mut state = visual_preview::fixture("containers");
        state.fleet.inventory_view.start_container(None);
        toggle_selection_menu(&mut state, SelectionMenu::Container(ContainerField::Engine));
        let mut runtime = Runtime::new(state, view, (840.0, 630.0), Env::new(true, 1.0));
        runtime.frame(0.0);
        let (x, y) = runtime.find("selection-menu-item-1").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.selection_menu.is_none());
        let engines = container_menu_items(&runtime.state, ContainerField::Engine);
        assert!(
            engines
                .iter()
                .any(|item| item.label == "Podman" && item.selected)
        );
        assert!(runtime.find(ContainerField::Host.key()).is_some());
    }

    #[test]
    fn hive_opens_cluster_and_container_editors_and_new_research_shows_local_compute() {
        for (preview, button, expected_input) in [
            ("clusters", "hive-add-cluster", "hive-inventory-name"),
            ("containers", "hive-add-container", "hive-container-image"),
        ] {
            let mut runtime = Runtime::new(
                visual_preview::fixture(preview),
                view,
                (840.0, 630.0),
                Env::new(true, 1.0),
            );
            runtime.frame(0.0);
            let (x, y) = runtime.find(button).unwrap();
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.0);
            assert!(runtime.find(expected_input).is_some());
        }
        let mut runtime = Runtime::new(
            visual_preview::fixture("research"),
            view,
            (840.0, 630.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("new-research-agent-compute").is_some());
    }
}
