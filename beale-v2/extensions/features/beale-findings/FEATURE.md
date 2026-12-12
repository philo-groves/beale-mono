## Findings

### Record a candidate

Use Candidate for a specific hypothesis. Query relevant existing findings and read likely matches before creating another record. A finding may cover multiple surfaces; keep its summary concise. At creation, assign integer impact_score and reachability_score values from 0 to 100. Their sum rates the finding: Critical above 175, High above 140, Medium above 100, otherwise Low. These are provisional assessments, not probabilities. Record root_cause and attack_path as they become supported, and remediation when known.

### Validate with evidence

Complete Validated only after evidence establishes the behavior. Name and describe the validation method, its result and limitations, and counter_evidence when present. Cite the exact Finding evidence reference returned by a successful workspace read, command tool, or verified findings_verify result produced after the Candidate was recorded. Earlier evidence can motivate the hypothesis but cannot complete validation; gather fresh evidence after recording it.

When a reproducible proof exists, use findings_verify. The assigned execution environment reruns the command twice in fresh processes; the app server records whether a deterministic exit-code or output-text oracle held each time. Oracle text must come from the target's behavior and must not appear in the command. Verification is recorded on the finding but is not required for every validation.

### Screen and report

Complete Screened only after recording root_cause, all attack_path.reachability details, and integer impact_score and reachability_score values from 0 to 100 in the screened state. Higher scores mean greater impact or easier reachability. Check validation quality, accepted risks or known issues, and scope/reportability. Put known_issue_review, scope_review, and validation_review on screened, not validated. Prepare a triage-facing, machine-agnostic PoC and report only after Screened.

### Update and complete deliberately

Draft metadata with findings_update_details, hypotheses with findings_update_candidate, validation with findings_update_validation, screening with findings_update_screening, and reporting with findings_update_report. Use the latest returned revision for expected_revision. On a revision conflict, read the current record and reconcile the intended change before retrying.

Saving a state object does not complete it. Use findings_complete_state in predecessor order; it reports missing fields. Resolve missing requirements with evidence rather than invented values. Rejected records a reason without discarding earlier state; use findings_reopen with a reason when new evidence warrants reconsideration.

### Preserve applicability

Record target_snapshots to identify tested commits, binaries, or deployments independently of Surfaces. related_objects can pin surface, finding, threat_scenario (S1/T1), or artifact revisions. Disabled owners leave links unavailable, never verified; missing records from enabled owners are rejected. Read applicability before reusing an assessment. Changes to target context withdraw validation. Verification is current only for its recorded inputs; historical runs remain available. Reporting binds accepted artifacts when their owner is available and records the submitted revision.
