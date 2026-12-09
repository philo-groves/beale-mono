//! Domain Findings with host-owned revision and evidence checks.
use super::*;
use beale_contracts::{findings::EvidenceRef, research::*, workspace_mode::WorkspaceMode};
use beale_storage::rusqlite::{Connection, OptionalExtension, params};

pub const GUIDANCE: &str = "## Findings\n\nUse research_findings_create for a question or claim, research_findings_update for the selected domain's typed details and revision-bound dependencies, and research_findings_assess for an evidence-backed assessment. Query and read existing records first. Updates withdraw the previous assessment; changes to dependencies make it stale. Assessment binds cited successful tool results to their content digests, including earlier source retrievals; it does not independently prove the conclusion. Cite tool_call evidence alongside source references and explain its relevance. Reviewed proof is not formal verification; valid solution does not establish uniqueness or optimality; reproducible decode does not establish historical correctness. Preserve uncertainty and counter-evidence. Do not use Security's screening, impact scores, or PoC lifecycle for these records.";
pub const MIGRATION: &str = "CREATE TABLE research_findings(workspace_id TEXT NOT NULL,id TEXT NOT NULL,revision INTEGER NOT NULL,record_json TEXT NOT NULL,PRIMARY KEY(workspace_id,id)); CREATE TABLE research_finding_revisions(workspace_id TEXT NOT NULL,id TEXT NOT NULL,number INTEGER NOT NULL,record_json TEXT NOT NULL,PRIMARY KEY(workspace_id,id,number));";

pub fn profile(mode: WorkspaceMode) -> beale_feature_api::FeatureProfile {
    if mode == WorkspaceMode::Security {
        return beale_feature_api::FeatureProfile {
            name: FEATURE_NAME,
            use_case: FEATURE.use_case,
            guidance: PROMPT_EXTENSION,
            definitions: super::definitions(),
        };
    }
    beale_feature_api::FeatureProfile {
        name: "Findings",
        use_case: "Maintain domain-specific conclusions, evidence, dependencies, and assessment history.",
        guidance: GUIDANCE,
        definitions: definitions(mode),
    }
}
fn strings() -> Value {
    json!({"type":"array","maxItems":64,"items":{"type":"string"}})
}
fn object(properties: Value, required: Vec<String>) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn detail_schema(mode: WorkspaceMode) -> Value {
    let example = serde_json::to_value(Details::draft(mode).expect("research mode"))
        .expect("serializable details");
    let mut properties = serde_json::Map::new();
    for (key, value) in example.as_object().expect("details object") {
        let schema = if key == "mode" {
            json!({"type":"string","enum":[value]})
        } else if key == "sources" {
            json!({"type":"array","maxItems":64,"items":object(json!({"reference":{"type":"string"},"passage":{"type":"string"},"provenance":{"type":"string"},"independence_group":{"type":"string"}}),vec!["reference".into(),"passage".into(),"provenance".into(),"independence_group".into()])})
        } else if key == "timeline" {
            json!({"type":"array","maxItems":64,"items":object(json!({"when":{"type":"string"},"description":{"type":"string"},"source":{"type":"string"}}),vec!["when".into(),"description".into(),"source".into()])})
        } else if value.is_array() {
            strings()
        } else {
            json!({"type":"string"})
        };
        properties.insert(key.clone(), schema);
    }
    let required = properties.keys().cloned().collect();
    object(Value::Object(properties), required)
}
pub fn definitions(mode: WorkspaceMode) -> Vec<Value> {
    if mode == WorkspaceMode::Security {
        return vec![];
    }
    let evidence = json!({"type":"array","maxItems":32,"items":{"type":"object","properties":{"kind":{"type":"string","enum":["tool_call","artifact","surface","document","url","other"]},"reference":{"type":"string"},"note":{"type":"string"}},"required":["kind","reference"],"additionalProperties":false}});
    let mut out = Vec::new();
    for (name, description, properties, required) in [
        (
            TOOLS[0],
            "List domain findings in this workspace; follow next_offset.",
            json!({"offset":{"type":"integer","minimum":0},"text":{"type":"string"}}),
            vec![],
        ),
        (
            TOOLS[1],
            "Read a domain finding and whether its assessment dependencies are still current.",
            json!({"id":{"type":"string"}}),
            vec!["id"],
        ),
        (
            TOOLS[2],
            "Create a draft question or claim. This does not establish a conclusion.",
            json!({"title":{"type":"string"},"summary":{"type":"string"},"question":{"type":"string"}}),
            vec!["title", "summary", "question"],
        ),
        (
            TOOLS[3],
            "Replace the domain details at the observed revision. This withdraws any assessment. Dependencies must cite current, assessed findings in this workspace.",
            json!({"id":{"type":"string"},"expected_revision":{"type":"integer","minimum":1},"title":{"type":"string"},"summary":{"type":"string"},"question":{"type":"string"},"entity_ids":strings(),"dependencies":{"type":"array","maxItems":32,"items":{"type":"object","properties":{"id":{"type":"string"},"revision":{"type":"integer","minimum":1}},"required":["id","revision"],"additionalProperties":false}},"details":detail_schema(mode),"reason":{"type":"string"}}),
            vec![
                "id",
                "expected_revision",
                "title",
                "summary",
                "question",
                "entity_ids",
                "dependencies",
                "details",
                "reason",
            ],
        ),
        (
            TOOLS[4],
            "Record a domain assessment with supporting tool evidence, source references, rationale and limitations. This records an assessment, not automatic formal verification or publication.",
            json!({"id":{"type":"string"},"expected_revision":{"type":"integer","minimum":1},"outcome":{"type":"string","enum":Outcome::for_mode(mode)},"rationale":{"type":"string"},"evidence_refs":evidence,"limitations":strings()}),
            vec![
                "id",
                "expected_revision",
                "outcome",
                "rationale",
                "evidence_refs",
                "limitations",
            ],
        ),
        (
            TOOLS[5],
            "Read revision history with before/after content. Follow next_offset.",
            json!({"id":{"type":"string"},"offset":{"type":"integer","minimum":0}}),
            vec!["id"],
        ),
    ] {
        out.push(json!({"type":"function","name":name,"description":description,"parameters":object(properties,required.into_iter().map(str::to_owned).collect())}));
    }
    out
}
pub fn command(name: &str, args: &Value) -> Result<Command> {
    let action = match name {
        "research_findings_query" => "query",
        "research_findings_read" => "read",
        "research_findings_create" => "create",
        "research_findings_update" => "update",
        "research_findings_assess" => "assess",
        "research_findings_history" => "history",
        _ => bail!(ToolError::invalid("unknown research findings tool")),
    };
    let mut value = args
        .as_object()
        .context(ToolError::invalid("arguments must be an object"))?
        .clone();
    ensure!(
        !value.contains_key("action"),
        ToolError::invalid("unexpected action")
    );
    value.insert("action".into(), json!(action));
    input(Value::Object(value)).map_err(Into::into)
}
pub(super) fn mode(db: &Connection, workspace: &str) -> Result<WorkspaceMode> {
    let mode: Option<Option<i32>> = db
        .query_row(
            "SELECT mode FROM workspaces WHERE id=?1",
            [workspace],
            |r| r.get(0),
        )
        .optional()?;
    WorkspaceMode::try_from(
        mode.context(ToolError::rejected("workspace is not registered"))?
            .unwrap_or(0),
    )
    .map_err(Into::into)
}
fn text(value: &str, max: usize) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= max && !value.contains('\0'),
        ToolError::invalid("invalid research text")
    );
    Ok(())
}
fn bounded(value: &Value) -> Result<()> {
    match value {
        Value::String(s) => ensure!(
            s.len() <= 16000 && !s.contains('\0'),
            ToolError::invalid("research field is too large")
        ),
        Value::Array(a) => {
            ensure!(a.len() <= 64, ToolError::invalid("too many research items"));
            for v in a {
                if let Value::String(value) = v {
                    text(value, 16000)?;
                }
                bounded(v)?;
            }
        }
        Value::Object(o) => {
            for v in o.values() {
                bounded(v)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn load_record(db: &Connection, workspace: &str, id: &str) -> Result<Record> {
    let raw: String = db
        .query_row(
            "SELECT record_json FROM research_findings WHERE workspace_id=?1 AND id=?2",
            params![workspace, id],
            |r| r.get(0),
        )
        .optional()?
        .context(ToolError::invalid("research finding not found"))?;
    Ok(serde_json::from_str(&raw)?)
}
fn get(db: &Connection, workspace: &str, id: &str) -> Result<Record> {
    fn visit(
        db: &Connection,
        workspace: &str,
        id: &str,
        active: &mut std::collections::HashSet<String>,
        cache: &mut std::collections::HashMap<String, Record>,
        budget: &mut usize,
    ) -> Result<Record> {
        if let Some(record) = cache.get(id) {
            return Ok(record.clone());
        }
        ensure!(
            *budget > 0 && active.len() < 32 && active.insert(id.to_owned()),
            ToolError::rejected("cyclic or excessive finding dependencies")
        );
        *budget -= 1;
        let mut record = load_record(db, workspace, id)?;
        if let Some(a) = record.assessment.as_mut() {
            a.current = record.dependencies.iter().all(|d| {
                visit(db, workspace, &d.id, active, cache, budget).is_ok_and(|r| {
                    r.revision == d.revision && r.assessment.is_some_and(|a| a.current)
                })
            });
        }
        active.remove(id);
        cache.insert(id.to_owned(), record.clone());
        Ok(record)
    }
    visit(
        db,
        workspace,
        id,
        &mut Default::default(),
        &mut Default::default(),
        &mut 256,
    )
}
fn validate_dependencies(db: &Connection, workspace: &str, record: &Record) -> Result<()> {
    fn visit(
        db: &Connection,
        workspace: &str,
        id: &str,
        active: &mut std::collections::HashSet<String>,
        seen: &mut std::collections::HashSet<String>,
    ) -> Result<()> {
        ensure!(
            !active.contains(id),
            ToolError::invalid("cyclic finding dependencies")
        );
        if seen.contains(id) {
            return Ok(());
        }
        ensure!(
            seen.len() < 256 && active.len() < 32,
            ToolError::invalid("excessive finding dependencies")
        );
        seen.insert(id.to_owned());
        active.insert(id.to_owned());
        for dependency in load_record(db, workspace, id)?.dependencies {
            visit(db, workspace, &dependency.id, active, seen)?;
        }
        active.remove(id);
        Ok(())
    }
    let mut active = std::collections::HashSet::from([record.id.clone()]);
    let mut seen = std::collections::HashSet::from([record.id.clone()]);
    for dependency in &record.dependencies {
        visit(db, workspace, &dependency.id, &mut active, &mut seen)?;
    }
    Ok(())
}
fn validate_assessment(record: &Record, outcome: Outcome) -> Result<()> {
    ensure!(
        Outcome::for_mode(record.details.mode()).contains(&outcome),
        ToolError::invalid("outcome does not belong to workspace mode")
    );
    if outcome == Outcome::Inconclusive {
        return Ok(());
    }
    match &record.details {
        Details::Mathematics {
            statement,
            proof,
            proof_obligations,
            counterexample,
            ..
        } => {
            text(statement, 16000)?;
            if outcome == Outcome::Counterexample {
                text(counterexample, 16000)?;
            } else {
                text(proof, 16000)?;
                ensure!(
                    proof_obligations.is_empty(),
                    ToolError::rejected("proof obligations remain open")
                );
            }
        }
        Details::History {
            claim,
            sources,
            interpretation,
            ..
        } => {
            text(claim, 16000)?;
            text(interpretation, 16000)?;
            ensure!(
                !sources.is_empty(),
                ToolError::rejected("historical assessment requires cited sources")
            );
            for s in sources {
                text(&s.reference, 512)?;
                text(&s.passage, 16000)?;
                text(&s.provenance, 4000)?;
                text(&s.independence_group, 200)?;
            }
            if outcome == Outcome::Corroborated {
                ensure!(
                    sources
                        .iter()
                        .map(|s| &s.independence_group)
                        .collect::<std::collections::HashSet<_>>()
                        .len()
                        > 1,
                    ToolError::rejected("corroboration requires independent source groups")
                );
            }
        }
        Details::Puzzles {
            rules,
            solution,
            steps,
            validity,
            ..
        } => {
            ensure!(
                !rules.is_empty(),
                ToolError::rejected("puzzle rules are missing")
            );
            text(validity, 16000)?;
            if outcome == Outcome::ValidSolution {
                text(solution, 16000)?;
                ensure!(
                    !steps.is_empty(),
                    ToolError::rejected("solution steps are missing")
                );
            }
        }
        Details::Investigations {
            claim,
            hypotheses,
            corroboration,
            conclusion,
            ..
        } => {
            text(claim, 16000)?;
            ensure!(
                !hypotheses.is_empty(),
                ToolError::rejected("record the hypotheses considered")
            );
            text(conclusion, 16000)?;
            if outcome == Outcome::Supported {
                text(corroboration, 16000)?;
            }
        }
        Details::Ciphers {
            ciphertext,
            transcription,
            plaintext,
            transformations,
            verification,
            ..
        } => {
            text(ciphertext, 16000)?;
            text(transcription, 16000)?;
            text(verification, 16000)?;
            if outcome == Outcome::ReproducibleDecode {
                text(plaintext, 16000)?;
                ensure!(
                    !transformations.is_empty(),
                    ToolError::rejected("decoding transformations are missing")
                );
            }
        }
    }
    Ok(())
}
fn evidence(
    db: &Connection,
    workspace: &str,
    refs: &[EvidenceRef],
    pending: &[PendingSource<'_>],
) -> Result<Vec<beale_contracts::findings::EvidenceDigest>> {
    ensure!(
        refs.len() <= 32,
        ToolError::invalid("too many evidence references")
    );
    let mut digests = Vec::new();
    for r in refs {
        text(&r.reference, 512)?;
        if let Some(note) = &r.note {
            text(note, 1000)?;
        }
        if r.kind != EvidenceKind::ToolCall {
            continue;
        }
        if let Some(source) = beale_storage::tool_evidence::lookup(db, workspace, &r.reference)? {
            ensure!(
                [
                    "read",
                    "bash",
                    "sh",
                    "powershell",
                    "shell",
                    "web_fetch",
                    "runbook_status"
                ]
                .contains(&source.name.as_str()),
                ToolError::rejected("tool is not assessment evidence")
            );
            digests.push(beale_contracts::findings::EvidenceDigest {
                reference: r.reference.clone(),
                sha256: source.output_sha256,
            });
            continue;
        }
        let output = if let Some(p) = pending.iter().find(|p| {
            p.id == r.reference
                && !p.is_error
                && [
                    "read",
                    "bash",
                    "sh",
                    "powershell",
                    "shell",
                    "web_fetch",
                    "runbook_status",
                ]
                .contains(&p.name)
        }) {
            p.output.to_owned()
        } else {
            db.query_row("SELECT c.output FROM session_tool_calls c JOIN sessions s ON s.id=c.session_id WHERE s.workspace_id=?1 AND c.id=?2 AND c.is_error=0 AND c.name IN ('read','bash','sh','zsh','powershell','shell','web_fetch','runbook_status')",params![workspace,r.reference],|r|r.get::<_,String>(0)).optional()?.context(ToolError::rejected("evidence must reference a successful source or execution tool in this workspace"))?
        };
        ensure!(
            !output.is_empty(),
            ToolError::rejected("empty evidence output")
        );
        digests.push(beale_contracts::findings::EvidenceDigest {
            reference: r.reference.clone(),
            sha256: format!("{:x}", Sha256::digest(output.as_bytes())),
        });
    }
    ensure!(
        !digests.is_empty(),
        ToolError::rejected("assessment requires tool-backed evidence")
    );
    Ok(digests)
}
pub(super) fn execute_connection(
    db: &Connection,
    context: &ToolContext<'_>,
    command: Command,
) -> Result<Response> {
    let workspace = context.workspace_id;
    let mode = mode(db, workspace)?;
    ensure!(
        mode != WorkspaceMode::Security,
        ToolError::rejected("use Security findings for this workspace")
    );
    let (mut record, expected, reason, before) = match command {
        Command::Query {
            offset,
            text: query,
        } => {
            ensure!(
                offset <= 100000 && query.len() <= 1000,
                ToolError::invalid("invalid query")
            );
            let mut statement=db.prepare("SELECT id FROM research_findings WHERE workspace_id=?1 AND instr(lower(record_json),lower(?2))>0 ORDER BY id LIMIT 11 OFFSET ?3")?;
            let ids = statement
                .query_map(params![workspace, query, offset], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let next_offset = (ids.len() > 10).then_some(offset + 10);
            let records = ids
                .into_iter()
                .take(10)
                .map(|id| get(db, workspace, &id))
                .collect::<Result<Vec<_>>>()?;
            return Ok(Response::Page {
                records,
                next_offset,
            });
        }
        Command::Read { id } => {
            return Ok(Response::Record {
                record: Box::new(get(db, workspace, &id)?),
            });
        }
        Command::History { id, offset } => {
            let _ = get(db, workspace, &id)?;
            ensure!(
                offset <= 100000,
                ToolError::invalid("invalid history offset")
            );
            let mut statement=db.prepare("SELECT record_json FROM research_finding_revisions WHERE workspace_id=?1 AND id=?2 ORDER BY number DESC LIMIT 6 OFFSET ?3")?;
            let rows = statement
                .query_map(params![workspace, id, offset], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let next_offset = (rows.len() > 5).then_some(offset + 5);
            let revisions = rows
                .iter()
                .take(5)
                .map(|s| serde_json::from_str(s).map_err(Into::into))
                .collect::<Result<Vec<_>>>()?;
            return Ok(Response::History {
                revisions,
                next_offset,
            });
        }
        Command::Create {
            title,
            summary,
            question,
        } => {
            let now = now_ms()?;
            (
                Record {
                    id: format!("R{}", uuid::Uuid::new_v4().simple()),
                    workspace_id: workspace.into(),
                    title,
                    summary,
                    question,
                    entity_ids: vec![],
                    dependencies: vec![],
                    details: Details::draft(mode).context("research mode required")?,
                    assessment: None,
                    revision: 1,
                    created_at_ms: now,
                    updated_at_ms: now,
                },
                0,
                "Created draft".to_owned(),
                String::new(),
            )
        }
        Command::Update {
            id,
            expected_revision,
            title,
            summary,
            question,
            entity_ids,
            dependencies,
            details,
            reason,
        } => {
            ensure!(
                expected_revision > 0,
                ToolError::invalid("expected_revision must be positive")
            );
            let mut record = get(db, workspace, &id)?;
            let before = serde_json::to_string(&record)?;
            ensure!(
                details.mode() == mode,
                ToolError::invalid("details do not match workspace mode")
            );
            record.title = title;
            record.summary = summary;
            record.question = question;
            record.entity_ids = entity_ids;
            record.dependencies = dependencies;
            record.details = *details;
            record.assessment = None;
            (record, expected_revision, reason, before)
        }
        Command::Assess {
            id,
            expected_revision,
            outcome,
            rationale,
            evidence_refs,
            limitations,
        } => {
            ensure!(
                expected_revision > 0,
                ToolError::invalid("expected_revision must be positive")
            );
            let mut record = get(db, workspace, &id)?;
            let before = serde_json::to_string(&record)?;
            validate_assessment(&record, outcome)?;
            text(&rationale, 16000)?;
            let digests = evidence(db, workspace, &evidence_refs, context.pending)?;
            record.assessment = Some(Assessment {
                outcome,
                rationale,
                evidence_refs,
                evidence_digests: digests,
                limitations,
                at_ms: now_ms()?,
                current: true,
            });
            (
                record,
                expected_revision,
                "Recorded assessment".into(),
                before,
            )
        }
    };
    ensure!(
        expected == 0 || expected == record.revision,
        ToolError::rejected("finding revision changed; read it again")
    );
    text(&record.title, 200)?;
    text(&record.summary, 4000)?;
    text(&record.question, 4000)?;
    text(&reason, 2000)?;
    bounded(&serde_json::to_value(&record.details)?)?;
    ensure!(
        record.entity_ids.len() <= 32 && record.dependencies.len() <= 32,
        ToolError::invalid("too many dependencies")
    );
    for id in &record.entity_ids {
        ensure!(
            id.starts_with('S') && id[1..].parse::<u64>().is_ok_and(|v| v > 0),
            ToolError::invalid("invalid research map ID")
        );
    }
    validate_dependencies(db, workspace, &record)?;
    for d in &record.dependencies {
        ensure!(d.id != record.id, ToolError::invalid("self dependency"));
        let dependency = get(db, workspace, &d.id)?;
        ensure!(
            dependency.revision == d.revision
                && dependency.assessment.is_some_and(|a| a.current
                    && !matches!(
                        a.outcome,
                        Outcome::Inconclusive | Outcome::Disputed | Outcome::Refuted
                    )),
            ToolError::rejected("dependency is stale or has no supporting assessment")
        );
    }
    if expected > 0 {
        record.revision = record
            .revision
            .checked_add(1)
            .context("revision overflow")?;
    }
    record.updated_at_ms = now_ms()?;
    bounded(&serde_json::to_value(&record)?)?;
    let after = serde_json::to_string(&record)?;
    ensure!(
        after.len() <= 64000,
        ToolError::invalid("research record is too large")
    );
    let revision = beale_contracts::findings::Revision {
        number: record.revision,
        at_ms: record.updated_at_ms,
        session_id: context.session_id.into(),
        reason,
        before_json: before,
        after_json: after.clone(),
    };
    db.execute("INSERT INTO research_findings(workspace_id,id,revision,record_json) VALUES(?1,?2,?3,?4) ON CONFLICT(workspace_id,id) DO UPDATE SET revision=excluded.revision,record_json=excluded.record_json",params![workspace,record.id,i64::try_from(record.revision)?,after])?;
    db.execute("INSERT INTO research_finding_revisions(workspace_id,id,number,record_json) VALUES(?1,?2,?3,?4)",params![workspace,record.id,i64::try_from(record.revision)?,serde_json::to_string(&revision)?])?;
    Ok(Response::Record {
        record: Box::new(record),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assessment_accepts_durable_guest_evidence_but_rejects_other_workspaces_and_tools() {
        let (root, db) = setup(WorkspaceMode::Mathematics);
        db.with_connection(|connection| {
            let mut source = beale_storage::tool_evidence::Source {
                id: "guest-tool-example".into(),
                workspace_id: "workspace-example".into(),
                session_id: "session-example".into(),
                assignment_id: "assignment-example".into(),
                name: "bash".into(),
                output_sha256: beale_storage::tool_evidence::digest("Synthetic calculation result"),
                agent_role: "worker".into(),
                started_at_ms: 100,
            };
            beale_storage::tool_evidence::record(connection, &source)?;
            let refs = vec![EvidenceRef {
                kind: EvidenceKind::ToolCall,
                reference: source.id.clone(),
                note: None,
            }];
            let accepted = evidence(connection, "workspace-example", &refs, &[])?;
            assert_eq!(accepted[0].sha256, source.output_sha256);
            assert!(evidence(connection, "workspace-other", &refs, &[]).is_err());
            source.id = "metadata-tool-example".into();
            source.name = "findings_read".into();
            beale_storage::tool_evidence::record(connection, &source)?;
            assert!(
                evidence(
                    connection,
                    "workspace-example",
                    &[EvidenceRef {
                        kind: EvidenceKind::ToolCall,
                        reference: source.id,
                        note: None
                    }],
                    &[]
                )
                .is_err()
            );
            Ok(())
        })
        .unwrap();
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    fn setup(mode: WorkspaceMode) -> (std::path::PathBuf, HostDatabase) {
        let root =
            std::env::temp_dir().join(format!("beale-domain-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&root).unwrap();
        migrate(&db).unwrap();
        db.replace_workspaces(&[beale_storage::WorkspaceRow {
            id: "workspace-example".into(),
            name: "Example study".into(),
            directory: "example-directory".into(),
            mode: Some(mode),
        }])
        .unwrap();
        (root, db)
    }
    fn ctx<'a>(pending: &'a [PendingSource<'a>]) -> ToolContext<'a> {
        ToolContext {
            references: None,
            workspace_id: "workspace-example",
            session_id: "session-example",
            evidence_role: None,
            pending,
        }
    }
    fn record(response: Response) -> Record {
        match response {
            Response::Record { record } => *record,
            _ => panic!("record expected"),
        }
    }
    fn create(db: &HostDatabase) -> Record {
        record(
            db.research_command(
                &ctx(&[]),
                Command::Create {
                    title: "Example result".into(),
                    summary: "Synthetic study".into(),
                    question: "Does the example claim hold?".into(),
                },
            )
            .unwrap(),
        )
    }
    fn update(r: &Record, details: Details, dependencies: Vec<Dependency>) -> Command {
        Command::Update {
            id: r.id.clone(),
            expected_revision: r.revision,
            title: r.title.clone(),
            summary: r.summary.clone(),
            question: r.question.clone(),
            entity_ids: vec![],
            dependencies,
            details: Box::new(details),
            reason: "Revise synthetic evidence".into(),
        }
    }
    fn assess(r: &Record, outcome: Outcome) -> Command {
        Command::Assess {
            id: r.id.clone(),
            expected_revision: r.revision,
            outcome,
            rationale:
                "The cited example output supports this assessment under its stated assumptions."
                    .into(),
            evidence_refs: vec![EvidenceRef {
                kind: EvidenceKind::ToolCall,
                reference: "evidence-example".into(),
                note: Some("Synthetic evidence".into()),
            }],
            limitations: vec!["Synthetic example only".into()],
        }
    }
    fn source() -> PendingSource<'static> {
        PendingSource {
            id: "evidence-example",
            name: "read",
            output: "Synthetic source and derivation",
            is_error: false,
            agent_role: "",
            created_at_ms: 0,
        }
    }

    #[test]
    fn domain_session_findings_are_counted_as_low_for_heat() {
        let (root, db) = setup(WorkspaceMode::Mathematics);
        let created = create(&db);
        let page = crate::session_page(&db, "workspace-example", "session-example", 0, 50).unwrap();
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].id, created.id);
        assert_eq!(
            page.records[0].rating,
            beale_contracts::findings::Rating::Low
        );
        assert!(
            crate::session_page(&db, "workspace-example", "session-other", 0, 50)
                .unwrap()
                .records
                .is_empty()
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn modes_enforce_distinct_contracts_and_assessment_requirements() {
        for mode in WorkspaceMode::ALL
            .into_iter()
            .filter(|m| *m != WorkspaceMode::Security)
        {
            let (root, db) = setup(mode);
            let r = create(&db);
            assert_eq!(r.details.mode(), mode);
            assert!(super::super::execute(&db, &ctx(&[]), "findings_create", &json!({})).is_err());
            assert!(
                db.research_command(&ctx(&[]), assess(&r, Outcome::for_mode(mode)[0]))
                    .is_err()
            );
            let other = if mode == WorkspaceMode::Mathematics {
                WorkspaceMode::History
            } else {
                WorkspaceMode::Mathematics
            };
            assert!(
                db.research_command(
                    &ctx(&[]),
                    update(&r, Details::draft(other).unwrap(), vec![])
                )
                .is_err()
            );
            let saved = record(
                db.research_command(&ctx(&[source()]), assess(&r, Outcome::Inconclusive))
                    .unwrap(),
            );
            assert_eq!(saved.status_label(), "Inconclusive");
            assert_eq!(saved.assessment.as_ref().unwrap().evidence_digests.len(), 1);
            assert!(
                db.research_command(&ctx(&[source()]), assess(&r, Outcome::Inconclusive))
                    .is_err()
            );
            let withdrawn = record(
                db.research_command(&ctx(&[]), update(&saved, saved.details.clone(), vec![]))
                    .unwrap(),
            );
            assert!(withdrawn.assessment.is_none());
            for tool in definitions(mode) {
                assert!(FEATURE.owns_tool(tool["name"].as_str().unwrap()));
            }
            drop(db);
            std::fs::remove_dir_all(root).unwrap();
        }
        let (root, db) = setup(WorkspaceMode::Security);
        assert!(
            db.research_command(
                &ctx(&[]),
                Command::Create {
                    title: "Example".into(),
                    summary: "Example".into(),
                    question: "Example?".into()
                }
            )
            .is_err()
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn dependencies_withdraw_assessments_and_preserve_history() {
        let (root, db) = setup(WorkspaceMode::Mathematics);
        let a = create(&db);
        let mut details = a.details.clone();
        if let Details::Mathematics {
            statement,
            proof,
            proof_obligations,
            ..
        } = &mut details
        {
            *statement = "For the supplied example object, zero equals zero.".into();
            *proof = "Reflexivity.".into();
            proof_obligations.push("Check the stated domain.".into());
        }
        let a = record(
            db.research_command(&ctx(&[]), update(&a, details.clone(), vec![]))
                .unwrap(),
        );
        assert!(
            db.research_command(&ctx(&[source()]), assess(&a, Outcome::ReviewedProof))
                .is_err()
        );
        if let Details::Mathematics {
            proof_obligations, ..
        } = &mut details
        {
            proof_obligations.clear();
        }
        let a = record(
            db.research_command(&ctx(&[]), update(&a, details, vec![]))
                .unwrap(),
        );
        let a = record(
            db.research_command(&ctx(&[source()]), assess(&a, Outcome::ReviewedProof))
                .unwrap(),
        );
        let b = create(&db);
        let b = record(
            db.research_command(
                &ctx(&[]),
                update(
                    &b,
                    b.details.clone(),
                    vec![Dependency {
                        id: a.id.clone(),
                        revision: a.revision,
                    }],
                ),
            )
            .unwrap(),
        );
        let b = record(
            db.research_command(&ctx(&[source()]), assess(&b, Outcome::Inconclusive))
                .unwrap(),
        );
        assert!(b.assessment.unwrap().current);
        db.research_command(&ctx(&[]), update(&a, a.details.clone(), vec![]))
            .unwrap();
        let b = record(
            db.research_command(&ctx(&[]), Command::Read { id: b.id.clone() })
                .unwrap(),
        );
        assert_eq!(b.status_label(), "Needs review");
        match db
            .research_command(
                &ctx(&[]),
                Command::History {
                    id: a.id,
                    offset: 0,
                },
            )
            .unwrap()
        {
            Response::History { revisions, .. } => {
                assert_eq!(revisions.len(), 5);
                assert!(!revisions[0].before_json.is_empty());
            }
            _ => panic!("history expected"),
        }
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn domain_assessments_require_substantive_fields_and_independent_sources() {
        for mode in WorkspaceMode::ALL
            .into_iter()
            .filter(|m| *m != WorkspaceMode::Security)
        {
            let (root, db) = setup(mode);
            let r = create(&db);
            let mut value = serde_json::to_value(&r.details).unwrap();
            for (key, v) in value.as_object_mut().unwrap() {
                if key != "mode" && v.is_string() {
                    *v = json!("Synthetic example evidence");
                }
                if v.is_array()
                    && !["sources", "timeline", "proof_obligations"].contains(&key.as_str())
                {
                    *v = json!(["Synthetic example step"]);
                }
            }
            if mode == WorkspaceMode::History {
                value["sources"] = json!([
                    {"reference":"https://example.test/source-a","passage":"Example statement A","provenance":"Example archive A","independence_group":"example-a"},
                    {"reference":"https://example.test/source-b","passage":"Example statement B","provenance":"Example archive B","independence_group":"example-a"}
                ]);
            }
            let r = record(
                db.research_command(
                    &ctx(&[]),
                    update(&r, serde_json::from_value(value.clone()).unwrap(), vec![]),
                )
                .unwrap(),
            );
            let outcome = if mode == WorkspaceMode::History {
                Outcome::Corroborated
            } else {
                Outcome::for_mode(mode)[0]
            };
            let r = if mode == WorkspaceMode::History {
                assert!(
                    db.research_command(&ctx(&[source()]), assess(&r, outcome))
                        .is_err()
                );
                value["sources"][1]["independence_group"] = json!("example-b");
                record(
                    db.research_command(
                        &ctx(&[]),
                        update(&r, serde_json::from_value(value).unwrap(), vec![]),
                    )
                    .unwrap(),
                )
            } else {
                r
            };
            let r = record(
                db.research_command(&ctx(&[source()]), assess(&r, outcome))
                    .unwrap(),
            );
            assert_eq!(r.assessment.unwrap().outcome, outcome);
            drop(db);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn dependency_cycles_and_zero_revisions_are_rejected_atomically() {
        let (root, db) = setup(WorkspaceMode::Mathematics);
        let mut a = create(&db);
        if let Details::Mathematics {
            statement, proof, ..
        } = &mut a.details
        {
            *statement = "0 = 0".into();
            *proof = "Reflexivity".into();
        }
        let a = record(
            db.research_command(&ctx(&[]), update(&a, a.details.clone(), vec![]))
                .unwrap(),
        );
        let a = record(
            db.research_command(&ctx(&[source()]), assess(&a, Outcome::ReviewedProof))
                .unwrap(),
        );
        let b = create(&db);
        let b = record(
            db.research_command(
                &ctx(&[]),
                update(
                    &b,
                    a.details.clone(),
                    vec![Dependency {
                        id: a.id.clone(),
                        revision: a.revision,
                    }],
                ),
            )
            .unwrap(),
        );
        let b = record(
            db.research_command(&ctx(&[source()]), assess(&b, Outcome::ReviewedProof))
                .unwrap(),
        );
        assert!(
            db.research_command(
                &ctx(&[]),
                update(
                    &a,
                    a.details.clone(),
                    vec![Dependency {
                        id: b.id,
                        revision: b.revision
                    }]
                )
            )
            .is_err()
        );
        let mut command = update(&a, a.details.clone(), vec![]);
        if let Command::Update {
            expected_revision, ..
        } = &mut command
        {
            *expected_revision = 0;
        }
        assert!(db.research_command(&ctx(&[]), command).is_err());
        assert_eq!(
            record(
                db.research_command(&ctx(&[]), Command::Read { id: a.id })
                    .unwrap()
            )
            .revision,
            a.revision
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn research_http_enforces_auth_mode_and_feature_scope() {
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };
        use tower::ServiceExt;
        let (root, db) = setup(WorkspaceMode::History);
        let app = router("example-token".into(), db.clone());
        let request = |authorized, path| {
            let mut builder = Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/json");
            if authorized {
                builder = builder.header("authorization", "Bearer example-token");
            }
            builder.body(Body::from(json!({"workspace_id":"workspace-example","command":{"action":"create","title":"Example claim","summary":"Synthetic source study","question":"What does the source say?"}}).to_string())).unwrap()
        };
        assert_eq!(
            app.clone()
                .oneshot(request(false, PATH))
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
        db.set_feature_enabled(FEATURE_ID, false).unwrap();
        assert_eq!(
            app.clone()
                .oneshot(request(true, PATH))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        db.set_feature_enabled(FEATURE_ID, true).unwrap();
        db.set_extension_scope("feature", FEATURE_ID, false, &[])
            .unwrap();
        assert_eq!(
            app.clone()
                .oneshot(request(true, PATH))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        db.set_extension_scope("feature", FEATURE_ID, true, &[])
            .unwrap();
        assert_eq!(
            app.clone()
                .oneshot(request(true, PATH))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        let security_request = Request::builder()
            .method("POST")
            .uri(beale_contracts::findings::QUERY_PATH)
            .header("authorization", "Bearer example-token")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"workspace_id":"workspace-example","limit":10}).to_string(),
            ))
            .unwrap();
        assert_eq!(
            app.clone()
                .oneshot(security_request)
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        drop(app);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn evidence_is_workspace_bound_and_failed_updates_do_not_mutate() {
        let (root, db) = setup(WorkspaceMode::History);
        let r = create(&db);
        assert!(
            db.research_command(&ctx(&[]), assess(&r, Outcome::Inconclusive))
                .is_err()
        );
        let mut bad = source();
        bad.is_error = true;
        assert!(
            db.research_command(&ctx(&[bad]), assess(&r, Outcome::Inconclusive))
                .is_err()
        );
        assert_eq!(
            record(
                db.research_command(&ctx(&[]), Command::Read { id: r.id.clone() })
                    .unwrap()
            )
            .revision,
            1
        );
        let foreign = ToolContext {
            references: None,
            workspace_id: "foreign-example",
            session_id: "session-example",
            evidence_role: None,
            pending: &[],
        };
        assert!(
            db.research_command(&foreign, Command::Read { id: r.id })
                .is_err()
        );
        assert!(command(TOOLS[3],&json!({"id":"Rexample","expected_revision":1,"details":{"mode":"history","attacker_control":"not applicable"}})).is_err());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
