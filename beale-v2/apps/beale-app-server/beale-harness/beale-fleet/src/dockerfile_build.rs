//! Operator-owned Dockerfile build check shared by inventory submission and guest launch.
use beale_contracts::compute::{self, Container, ContainerEngine};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::io::AsyncReadExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockerfileBuildError {
    Invalid,
    Context,
    Engine,
    Timeout,
    PythonPackage,
    OsPackage,
    MissingContextFile,
    Network,
    Failed,
}

impl std::fmt::Display for DockerfileBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => "Dockerfile or image reference is invalid.",
            Self::Context => "Could not prepare the Dockerfile build context.",
            Self::Engine => "The selected container engine is unavailable on this app server.",
            Self::Timeout => "The Dockerfile build timed out after 10 minutes.",
            Self::PythonPackage => "A Python package is unavailable for the selected image. Check the pip install step and image architecture.",
            Self::OsPackage => "An operating-system package is unavailable for the selected image. Check the package install step.",
            Self::MissingContextFile => "A Dockerfile COPY or ADD source is absent from the build context. Only the Dockerfile is included.",
            Self::Network => "The container engine could not reach an image or package source.",
            Self::Failed => "The Dockerfile build failed. Run the same build on this app server for full diagnostics.",
        })
    }
}
impl std::error::Error for DockerfileBuildError {}

fn classify(stderr: &[u8]) -> DockerfileBuildError {
    let message = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    if message.contains("no matching distribution found for")
        || message.contains("could not find a version that satisfies the requirement")
    {
        DockerfileBuildError::PythonPackage
    } else if message.contains("unable to select packages")
        || message.contains("unable to locate package")
    {
        DockerfileBuildError::OsPackage
    } else if message.contains("copy failed")
        || message.contains("failed to calculate checksum")
        || message.contains("no such file or directory") && message.contains("copy")
    {
        DockerfileBuildError::MissingContextFile
    } else if message.contains("could not resolve")
        || message.contains("temporary failure in name resolution")
        || message.contains("network is unreachable")
        || message.contains("tls handshake timeout")
    {
        DockerfileBuildError::Network
    } else {
        DockerfileBuildError::Failed
    }
}

pub async fn build(container: &Container, context: &Path) -> Result<(), DockerfileBuildError> {
    let source = container
        .dockerfile
        .as_deref()
        .ok_or(DockerfileBuildError::Invalid)?;
    compute::validate_dockerfile(source).map_err(|_| DockerfileBuildError::Invalid)?;
    if container.image != compute::dockerfile_image(container.id, source) {
        return Err(DockerfileBuildError::Invalid);
    }
    std::fs::create_dir_all(context).map_err(|_| DockerfileBuildError::Context)?;
    std::fs::write(context.join("Dockerfile"), source)
        .map_err(|_| DockerfileBuildError::Context)?;
    std::fs::write(context.join(".dockerignore"), "*\n!Dockerfile\n")
        .map_err(|_| DockerfileBuildError::Context)?;
    let engine = match container.engine {
        ContainerEngine::Docker => "docker",
        ContainerEngine::Podman => "podman",
    };
    let mut command = beale_tools::process::contained_command(engine);
    command
        .current_dir(context)
        .args([
            "build",
            "--quiet",
            "--file",
            "Dockerfile",
            "--tag",
            &container.image,
            ".",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| DockerfileBuildError::Engine)?;
    let mut stdout = child.stdout.take().ok_or(DockerfileBuildError::Engine)?;
    let mut stderr = child.stderr.take().ok_or(DockerfileBuildError::Engine)?;
    let result = tokio::time::timeout(Duration::from_secs(600), async {
        let drain_stdout = async { tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await };
        let read_stderr = async {
            let mut tail = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let count = stderr.read(&mut chunk).await?;
                if count == 0 {
                    break;
                }
                tail.extend_from_slice(&chunk[..count]);
                if tail.len() > 32 * 1024 {
                    tail.drain(..tail.len() - 32 * 1024);
                }
            }
            Ok::<_, std::io::Error>(tail)
        };
        let (_, diagnostic) = tokio::try_join!(drain_stdout, read_stderr)
            .map_err(|_| DockerfileBuildError::Failed)?;
        let status = child
            .wait()
            .await
            .map_err(|_| DockerfileBuildError::Failed)?;
        if status.success() {
            Ok(())
        } else {
            Err(classify(&diagnostic))
        }
    })
    .await;
    match result {
        Ok(value) => value,
        Err(_) => {
            let _ = child.kill().await;
            Err(DockerfileBuildError::Timeout)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifies_build_output_without_returning_it() {
        assert_eq!(
            classify(b"No matching distribution found for example-package==9.9"),
            DockerfileBuildError::PythonPackage
        );
        assert_eq!(
            classify(b"ERROR: unable to select packages: example-package"),
            DockerfileBuildError::OsPackage
        );
        assert_eq!(
            classify(b"private build details"),
            DockerfileBuildError::Failed
        );
        assert!(
            !DockerfileBuildError::Failed
                .to_string()
                .contains("private build details")
        );
    }
}
