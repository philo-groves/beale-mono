//! Harness-owned startup for operator tasks without a parent or existing run.
use super::*;
use beale_contracts::swarm::tasks::TaskStatus;
use beale_swarm::store::ManualTask;

impl Service {
    pub(super) async fn apply_manual(
        &self,
        job: &ManualTask,
        state: Option<&crate::SessionState>,
    ) -> Result<()> {
        if !matches!(job.task.status, TaskStatus::Queued | TaskStatus::Blocked) {
            self.allocator.release(&job.run_id).await?;
            return self.store.discard_manual_intent(&job.task.id);
        }
        if self.store.assessment_obsolete(&job.task)? {
            self.allocator.release(&job.run_id).await?;
            return self.store.retire_assessment(job);
        }
        if !self
            .db
            .workspaces()?
            .iter()
            .any(|w| w.id == job.task.workspace_id)
            || !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &job.task.workspace_id)?
        {
            return self.store.manual_task_wait(
                job,
                "Waiting for this workspace to be registered with Swarm enabled.",
                crate::runner::now() + 30_000,
            );
        }
        if !self.store.manual_task_ready(job)? {
            return self.store.manual_task_wait(
                job,
                self.store.dependency_wait_reason(job)?,
                crate::runner::now() + 5_000,
            );
        }
        let result = self.start_manual(job, state).await;
        if result.is_err() {
            self.store.manual_task_wait(job,"Waiting for startup to recover. Check the app server's default model, workspace resources and compute availability.",crate::runner::now()+30_000)?;
        }
        result
    }
    async fn start_manual(
        &self,
        job: &ManualTask,
        state: Option<&crate::SessionState>,
    ) -> Result<()> {
        let config = if let Some(config) = &job.template {
            config.clone()
        } else {
            let Some(state) = state else {
                return Ok(());
            };
            let config = serde_json::to_value(prepare(state, &self.journal, job).await?)?;
            self.store.prepare_manual_task(&job.task.id, &config)?;
            config
        };
        let template: Template = serde_json::from_value(config.clone())?;
        ensure!(
            template.root.lease.assignment_id == job.run_id
                && template.root.session_id == job.session_id
                && template.root.workspace_id == job.task.workspace_id
                && template.root.agent_id == job.agent_id
                && template.root.parent_agent_id.is_none(),
            "manual template ownership mismatch"
        );
        let selection =
            beale_contracts::compute::Selection::for_purpose(job.cluster_id, job.task.spec.purpose);
        let Placement::Settled(Some(_runner)) = self.place(&template.root, selection).await? else {
            self.store.manual_task_wait(
                job,
                "Waiting for compute capacity or guest startup.",
                0,
            )?;
            return Ok(());
        };
        let _guard = self
            .dispatch
            .lock()
            .map_err(|_| anyhow::anyhow!("Swarm dispatch lock failed"))?;
        if !self
            .db
            .workspaces()?
            .iter()
            .any(|w| w.id == job.task.workspace_id)
            || !crate::features::applies(&self.db, beale_swarm::FEATURE_ID, &job.task.workspace_id)?
            || !self.store.manual_task_ready(job)?
        {
            return Ok(());
        }
        let run = Run {
            schema_version: swarm::SCHEMA_VERSION,
            id: job.run_id.clone(),
            workspace_id: job.task.workspace_id.clone(),
            session_id: job.session_id.clone(),
            flow: FlowId::lineage(),
            revision: 0,
            root_agent_id: job.agent_id.clone(),
            agents: vec![Agent {
                id: job.agent_id.clone(),
                assignment_id: job.run_id.clone(),
                parent_id: None,
                role: "task-worker".into(),
                task: job.task.spec.instructions.clone(),
                purpose: job.task.spec.purpose,
                status: AgentStatus::Queued,
                cancel_requested: false,
                outcome: None,
            }],
        };
        let now = i64::try_from(crate::runner::now())?;
        self.db.create_session(
            &beale_storage::SessionRow {
                id: job.session_id.clone(),
                workspace_id: job.task.workspace_id.clone(),
                title: job.task.spec.description.clone(),
                created_at_ms: now,
                last_message_at_ms: now,
                agent_name: String::new(),
            },
            None,
            |tx| self.store.admit_manual_task(tx, job, run, &config),
        )?;
        // The normal scheduler dispatches this durable root on its next pass.
        Ok(())
    }
}

async fn prepare(
    state: &crate::SessionState,
    journal: &Journal,
    job: &ManualTask,
) -> Result<Template> {
    let (provider, mode, model) = crate::quick_chat::default_model(state)
        .await
        .map_err(|_| anyhow::anyhow!("default research model is unavailable"))?;
    let profile = Profile {
        id: job.run_id.clone(),
        provider: match provider {
            crate::Provider::OpenAi => beale_contracts::v1::ProviderId::Openai as i32,
            crate::Provider::Xai => beale_contracts::v1::ProviderId::Xai as i32,
            crate::Provider::Anthropic => beale_contracts::v1::ProviderId::Anthropic as i32,
            crate::Provider::Zai => beale_contracts::v1::ProviderId::Zai as i32,
            crate::Provider::OpenRouter => beale_contracts::v1::ProviderId::Openrouter as i32,
            crate::Provider::Custom => beale_contracts::v1::ProviderId::Custom as i32,
        },
        method: match mode {
            crate::AuthMode::Subscription => beale_contracts::v1::AuthMethod::Subscription as i32,
            crate::AuthMode::ApiKey => beale_contracts::v1::AuthMethod::ApiKey as i32,
        },
        model,
        reasoning_effort: 0,
        custom_provider_id: String::new(),
    };
    prepare_with_profile(
        state,
        journal,
        job,
        profile,
        beale_providers::message_format(provider, mode),
    )
    .await
}

async fn prepare_with_profile(
    state: &crate::SessionState,
    journal: &Journal,
    job: &ManualTask,
    profile: Profile,
    format: beale_contracts::inference::MessageFormat,
) -> Result<Template> {
    let details = state
        .workspaces
        .details_for_host(&job.task.workspace_id)
        .map_err(|_| anyhow::anyhow!("workspace context unavailable"))?;
    let context =
        crate::review_workspace_context(&details.guidance, &details.rules, &details.surfaces, true);
    let workspace_mode = state.db.registered_workspace_mode(&job.task.workspace_id)?;
    let mut enabled = Vec::new();
    let mut definitions = beale_tools::definitions();
    for feature in crate::features::native_features() {
        // Goal Mode is a session lifecycle feature, not an implicit task goal.
        if feature.id == beale_goals::FEATURE_ID || feature.id == beale_fleet::FEATURE_ID {
            continue;
        }
        if crate::features::applies(&state.db, feature.id, &job.task.workspace_id)? {
            enabled.push(feature.id.to_owned());
            definitions.extend(feature.for_mode(workspace_mode).definitions);
        }
    }
    let mut plugins = Vec::new();
    for plugin in state.plugins.available(&job.task.workspace_id)? {
        plugins.push(
            state
                .plugins
                .snapshot(&plugin.name, &job.task.workspace_id)
                .await?,
        );
    }
    if plugins.iter().any(|p| p.manifest.has_tools) {
        definitions.push(beale_tools::plugin_call_definition());
    }
    // This root executes one already admitted task. Planning and queueing other
    // tasks, browsing the workspace backlog, or marking its own still-running
    // attempt complete are not actions available in this assignment.
    definitions.retain(|definition| {
        !matches!(
            definition["name"].as_str(),
            Some(
                beale_swarm::TASK_CREATE
                    | beale_swarm::TASK_QUEUE
                    | beale_swarm::TASK_LIST
                    | beale_swarm::TASK_COMPLETE
            )
        )
    });
    let mut catalog = crate::runner_contract::catalog_for_mode(
        workspace_mode,
        &definitions,
        &enabled,
        GuestOs::Linux,
    )
    .map_err(anyhow::Error::msg)?;
    if let Some(swarm) = catalog
        .features
        .iter_mut()
        .find(|feature| feature.id == beale_swarm::FEATURE_ID)
    {
        swarm.guidance = beale_swarm::TASK_WORKER_GUIDANCE.into();
    }
    let old = journal.workspace_snapshot(&job.task.workspace_id).ok();
    let mut paths = Vec::new();
    let root = state
        .workspaces
        .directory(&job.task.workspace_id)
        .map_err(|_| anyhow::anyhow!("workspace unavailable"))?;
    for name in ["workspace.json", "AGENTS.md", "RULES.md"] {
        if root.join(name).try_exists()? && !paths.iter().any(|p| p == name) {
            paths.push(name.into());
        }
    }
    let snapshot = journal.stage_task_workspace(
        &state.workspaces,
        &job.task.workspace_id,
        &paths,
        &plugins,
        old.as_ref().map(|s| s.revision.as_str()),
    )?;
    let guidance = catalog
        .features
        .iter()
        .map(|f| f.guidance.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mode_section = crate::system_prompt::workspace_mode(&details)?;
    let instructions = crate::system_prompt::load(
        state.workspaces.root(),
        &[
            &context,
            &guidance,
            &mode_section,
            "The harness routes this task to its selected compute. Local Only executes on the app-server host; explicit VM and container selections execute in that guest. Use the shell in the assigned tool catalog. The app server retains credentials and canonical records. Assess the task's completion and invalidation criteria using evidence.",
        ],
    )?;
    let prompt = format!(
        "Task ID: {}\n{}\n\n{}\n\nInvalidation condition: {}\nCompletion criteria: {}",
        job.task.id,
        job.task.spec.description,
        job.task.spec.instructions,
        job.task.spec.invalidation_condition,
        job.task.spec.completion_criteria
    );
    let root = Assignment {
        lease: Lease {
            assignment_id: job.run_id.clone(),
            epoch: 1,
        },
        runner_id: "pending-allocation".into(),
        lease_expires_at_ms: crate::runner::now() + 300_000,
        workspace_id: job.task.workspace_id.clone(),
        session_id: job.session_id.clone(),
        agent_id: job.agent_id.clone(),
        parent_agent_id: None,
        role: "task-worker".into(),
        turn_number: 1,
        purpose: job.task.spec.purpose,
        config_revision: 1,
        inference_profile_id: profile.id.clone(),
        instructions,
        tools: catalog.tools,
        features: catalog.features,
        plugins: snapshot.plugins,
        workspace_revision: snapshot.revision,
        files: snapshot.files,
        required_capabilities: catalog.required_capabilities,
        checkpoint: Checkpoint {
            schema_version: beale_contracts::agent_state::SCHEMA_VERSION,
            revision: 0,
            state: LoopState::new(format, vec![json!({"role":"user","content":prompt})]),
        },
    };
    Ok(Template {
        root,
        profile,
        continuations: std::collections::BTreeMap::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn manual_preparation_uses_registered_context_and_compiled_feature_contracts() {
        let path = std::env::temp_dir().join(format!(
            "beale-manual-preparation-example-{}",
            uuid::Uuid::new_v4()
        ));
        let _cleanup = super::super::tests::Cleanup(path.clone());
        let workspace = path.join("example-workspace");
        std::fs::create_dir_all(workspace.join(".beale")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::write(workspace.join("workspace.json"),serde_json::to_vec(&json!({"schemaVersion":8,"mode":"mathematics","workspaceId":id,"name":"Example workspace","directories":[],"surfaces":[],"rules":["Only synthetic fixtures are in scope."]})).unwrap()).unwrap();
        std::fs::write(workspace.join("AGENTS.md"), "Synthetic workspace guidance.").unwrap();
        let state = crate::build_state(
            "example-token".into(),
            beale_workspaces::WorkspaceStore::at(path.clone()).unwrap(),
        )
        .unwrap();
        state
            .db
            .replace_workspaces(&[beale_storage::WorkspaceRow {
                mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Mathematics),
                id: id.clone(),
                name: "Example workspace".into(),
                directory: workspace.to_string_lossy().into(),
            }])
            .unwrap();
        for feature in crate::features::native_features() {
            if feature.id != beale_goals::FEATURE_ID && feature.id != beale_fleet::FEATURE_ID {
                state.db.set_feature_enabled(feature.id, true).unwrap();
            }
        }
        let store = beale_swarm::Store::open(state.db.clone(), Registry::default()).unwrap();
        let request = swarm::tasks::client::operator::Submit {
            version: 1,
            workspace_id: id.clone(),
            operation_id: "manual-assembly".into(),
            queue: true,
            cluster_id: None,
            spec: swarm::tasks::TaskSpec {
                description: "Inspect synthetic fixture".into(),
                instructions: "Inspect the example input.".into(),
                invalidation_condition: "Fixture removed.".into(),
                completion_criteria: "Record evidence.".into(),
                priority: swarm::tasks::Priority::Normal,
                purpose: Purpose::Validation,
                depends_on: vec![],
            },
        };
        store.submit_task(&request).unwrap();
        let job = store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .remove(0);
        let journal = Journal::open(state.db.clone()).unwrap();
        std::fs::write(
            workspace.join("example-retained.txt"),
            "Canonical synthetic bytes",
        )
        .unwrap();
        let prior = journal
            .stage_workspace(
                &state.workspaces,
                &id,
                &["example-retained.txt".into()],
                &[],
                None,
            )
            .unwrap();
        std::fs::remove_file(workspace.join("example-retained.txt")).unwrap();
        let template = prepare_with_profile(
            &state,
            &journal,
            &job,
            Profile {
                id: job.run_id.clone(),
                provider: beale_contracts::v1::ProviderId::Openai as i32,
                method: beale_contracts::v1::AuthMethod::ApiKey as i32,
                model: "model-example".into(),
                reasoning_effort: 0,
                custom_provider_id: String::new(),
            },
            beale_contracts::inference::MessageFormat::Responses,
        )
        .await
        .unwrap();
        assert!(template.root.parent_agent_id.is_none());
        assert!(template.root.instructions.contains("Mathematics Mode"));
        assert!(template.root.instructions.contains("proof checker"));
        assert!(
            template
                .root
                .instructions
                .contains("remaining proof obligations")
        );
        assert!(
            !template
                .root
                .instructions
                .contains("Conduct authorized vulnerability research")
        );
        assert!(!template.root.files.contains(&prior.files[0]));
        assert!(
            journal
                .workspace_snapshot(&job.task.workspace_id)
                .unwrap()
                .files
                .contains(&prior.files[0])
        );
        assert_eq!(template.root.purpose, Purpose::Validation);
        assert!(
            template
                .root
                .instructions
                .contains("Only synthetic fixtures are in scope.")
        );
        assert!(
            template
                .root
                .instructions
                .contains("Synthetic workspace guidance.")
        );
        assert!(
            template
                .root
                .tools
                .iter()
                .any(|t| t.name == beale_swarm::TASK_STATUS)
        );
        for irrelevant in [
            beale_swarm::TASK_CREATE,
            beale_swarm::TASK_QUEUE,
            beale_swarm::TASK_LIST,
            beale_swarm::TASK_COMPLETE,
        ] {
            assert!(
                !template
                    .root
                    .tools
                    .iter()
                    .any(|tool| tool.name == irrelevant)
            );
        }
        assert!(template.root.files.iter().any(|f| f.path == "AGENTS.md"));
        assert!(
            template
                .root
                .files
                .iter()
                .any(|f| f.path == "workspace.json")
        );
        let hello = Hello {
            instance_id: "process-example".into(),
            os: GuestOs::Linux,
            architecture: Architecture::X86_64,
            environment: Environment::Container,
            capabilities: vec![
                beale_contracts::runner::LOOP_CAPABILITY.into(),
                beale_contracts::runner::TOOLS_CAPABILITY.into(),
                beale_contracts::swarm::artifacts::CAPABILITY.into(),
                beale_contracts::runner::VERIFIER_CAPABILITY.into(),
                beale_contracts::runner::RUNBOOK_CAPABILITY.into(),
            ],
        };
        // Templates retain host capabilities until the selected destination is known.
        let guest = template.root.clone();
        guest.validate(&hello).unwrap();
        let mut host = template.root.clone();
        crate::runner::local::prepare(&mut host).unwrap();
        assert!(
            host.tools
                .iter()
                .filter(|tool| tool.owner == ToolOwner::Base)
                .all(|tool| tool.location == ToolLocation::AppServer)
        );
        for tool in template
            .root
            .tools
            .iter()
            .filter(|tool| matches!(tool.name.as_str(), "findings_verify" | "runbook_run"))
        {
            assert!(
                host.tools
                    .iter()
                    .any(|host_tool| host_tool.name == tool.name
                        && host_tool.location == ToolLocation::AppServer)
            );
        }
        assert!(state.db.session(&job.session_id).unwrap().is_none());
        assert!(store.active().unwrap().is_empty());
        let encoded = serde_json::to_string(&template.root).unwrap();
        assert!(!encoded.contains("example-token") && !encoded.contains("model-example"));
    }
}
