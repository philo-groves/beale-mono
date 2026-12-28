//! Read-only reviewer context from the selected execution machine.
use anyhow::Result;
use beale_safety::{ReviewFileRead, ReviewInspector};
use beale_tools::Redactor;
use serde_json::Value;
use std::{future::Future, path::Path, pin::Pin};

#[derive(Clone, Copy)]
pub(crate) struct WorkspaceInspection<'a> {
    pub workspace: &'a Path,
    pub private: &'a Path,
    pub redactor: &'a Redactor,
}

#[derive(Clone, Copy)]
pub(crate) struct RemoteInspection<'a> {
    pub broker: &'a crate::runner::InspectionBroker,
    pub assignment: &'a beale_contracts::runner::Assignment,
    pub operation: &'a str,
    pub redactor: &'a Redactor,
}

#[derive(Clone, Copy)]
pub(crate) struct MachineInspection<'a> {
    pub db: &'a beale_storage::HostDatabase,
    pub workspace_id: &'a str,
    pub workspace: &'a Path,
    pub machine: &'a str,
    pub redactor: &'a Redactor,
}
impl ReviewInspector for MachineInspection<'_> {
    fn read<'a>(
        &'a self,
        request: &'a ReviewFileRead,
    ) -> Pin<Box<dyn Future<Output = Result<Value>> + Send + 'a>> {
        Box::pin(async move {
            let source = beale_fleet::read_machine_source(
                self.db,
                self.workspace_id,
                self.machine,
                &request.path,
                self.workspace,
            )
            .await?;
            beale_tools::inspection::redacted_page(
                &source,
                request.offset,
                request.limit,
                self.redactor,
            )
        })
    }
}
impl ReviewInspector for RemoteInspection<'_> {
    fn read<'a>(
        &'a self,
        request: &'a ReviewFileRead,
    ) -> Pin<Box<dyn Future<Output = Result<Value>> + Send + 'a>> {
        Box::pin(async move {
            let source = self
                .broker
                .inspect(self.assignment, self.operation, &request.path)
                .await?;
            beale_tools::inspection::redacted_page(
                &source,
                request.offset,
                request.limit,
                self.redactor,
            )
        })
    }
}

impl ReviewInspector for WorkspaceInspection<'_> {
    fn read<'a>(
        &'a self,
        request: &'a ReviewFileRead,
    ) -> Pin<Box<dyn Future<Output = Result<Value>> + Send + 'a>> {
        Box::pin(async move {
            let source =
                beale_tools::inspection::read_source(self.workspace, self.private, &request.path)
                    .await?;
            beale_tools::inspection::redacted_page(
                &source,
                request.offset,
                request.limit,
                self.redactor,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn inspection_is_paged_redacted_read_only_and_confined_to_workspace_source() {
        let root =
            std::env::temp_dir().join(format!("beale-review-example-{}", uuid::Uuid::new_v4()));
        let workspace = root.join("workspace");
        let private = workspace.join("private-host-state");
        tokio::fs::create_dir_all(&private).await.unwrap();
        let source = "# Example source\nprint('example-private-token-value')\n# naïve example\n";
        tokio::fs::write(workspace.join("example.py"), source)
            .await
            .unwrap();
        tokio::fs::write(private.join("state.sqlite"), "example private state")
            .await
            .unwrap();
        tokio::fs::write(root.join("outside.py"), "example outside source")
            .await
            .unwrap();
        tokio::fs::write(workspace.join("binary.dat"), [0, 255])
            .await
            .unwrap();
        let redactor = Redactor::new(["example-private-token-value".to_owned()]);
        let inspector = WorkspaceInspection {
            workspace: &workspace,
            private: &private,
            redactor: &redactor,
        };
        let first = inspector
            .read(&ReviewFileRead {
                path: "example.py".into(),
                offset: 0,
                limit: 17,
            })
            .await
            .unwrap();
        assert_eq!(first["eof"], false);
        assert_eq!(first["next_offset"], 17);
        let second = inspector
            .read(&ReviewFileRead {
                path: "example.py".into(),
                offset: 17,
                limit: 16384,
            })
            .await
            .unwrap();
        assert_eq!(second["eof"], true);
        assert!(
            !second["content"]
                .as_str()
                .unwrap()
                .contains("example-private-token-value")
        );
        assert!(
            second["content"]
                .as_str()
                .unwrap()
                .contains(beale_tools::redact::REDACTED)
        );
        assert_eq!(
            tokio::fs::read_to_string(workspace.join("example.py"))
                .await
                .unwrap(),
            source
        );
        for path in [
            "../outside.py".to_owned(),
            root.join("outside.py").to_string_lossy().into_owned(),
            "private-host-state/state.sqlite".into(),
            "binary.dat".into(),
            "missing.py".into(),
            ".".into(),
        ] {
            assert!(
                inspector
                    .read(&ReviewFileRead {
                        path,
                        offset: 0,
                        limit: 8192
                    })
                    .await
                    .is_err()
            );
        }
        for (offset, limit) in [(0, 0), (0, 16385), (8388609, 1)] {
            assert!(
                inspector
                    .read(&ReviewFileRead {
                        path: "example.py".into(),
                        offset,
                        limit
                    })
                    .await
                    .is_err()
            );
        }
        let boundary = redactor.redact(source).find('ï').unwrap() as u32 + 1;
        let page = inspector
            .read(&ReviewFileRead {
                path: "example.py".into(),
                offset: 0,
                limit: boundary,
            })
            .await
            .unwrap();
        assert_eq!(page["next_offset"], u64::from(boundary - 1));
        assert_eq!(page["eof"], false);
        let mut offset = 0;
        let mut joined = String::new();
        loop {
            let page = inspector
                .read(&ReviewFileRead {
                    path: "example.py".into(),
                    offset,
                    limit: 7,
                })
                .await
                .unwrap();
            joined.push_str(page["content"].as_str().unwrap());
            offset = page["next_offset"].as_u64().unwrap();
            if page["eof"] == true {
                break;
            }
        }
        assert_eq!(joined, redactor.redact(source));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("outside.py"), workspace.join("escaped.py"))
                .unwrap();
            assert!(
                inspector
                    .read(&ReviewFileRead {
                        path: "escaped.py".into(),
                        offset: 0,
                        limit: 8192
                    })
                    .await
                    .is_err()
            );
        }
        let resolved = root.canonicalize().unwrap();
        assert!(resolved.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        assert!(
            resolved
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("beale-review-example-")
        );
        std::fs::remove_dir_all(resolved).unwrap();
    }
}
