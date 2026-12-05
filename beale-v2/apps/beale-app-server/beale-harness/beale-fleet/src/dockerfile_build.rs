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
    MissingCommand,
    Permission,
    Failed,
}

impl std::fmt::Display for DockerfileBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => "Dockerfile or image reference is invalid.",
            Self::Context => "Could not prepare the Dockerfile build context.",
            Self::Engine => "The selected container engine is unavailable or inaccessible on this app server.",
            Self::Timeout => "The Dockerfile build timed out after 10 minutes.",
            Self::PythonPackage => "A Python package is unavailable for the selected image. Check the pip install step and image architecture.",
            Self::OsPackage => "An operating-system package is unavailable for the selected image. Check the package install step.",
            Self::MissingContextFile => "A Dockerfile COPY or ADD source is absent from the build context. Only the Dockerfile is included.",
            Self::Network => "The container engine could not reach an image or package source.",
            Self::MissingCommand => "A command used by the Dockerfile is unavailable in the selected image.",
            Self::Permission => "A Dockerfile build step lacks permission to access a file or run a command.",
            Self::Failed => "A Dockerfile build step failed.",
        })
    }
}
impl std::error::Error for DockerfileBuildError {}

#[derive(Clone, Debug)]
pub struct DockerfileBuildFailure {
    pub kind: DockerfileBuildError,
    pub diagnostic: String,
}

impl From<DockerfileBuildError> for DockerfileBuildFailure {
    fn from(kind: DockerfileBuildError) -> Self {
        Self {
            kind,
            diagnostic: kind.to_string(),
        }
    }
}

fn number_after(message: &str, prefix: &str) -> Option<u32> {
    let suffix = message.rsplit_once(prefix)?.1.trim_start();
    let digits: String = suffix
        .chars()
        .take_while(char::is_ascii_digit)
        .take(6)
        .collect();
    (!digits.is_empty()).then(|| digits.parse().ok()).flatten()
}

fn package_hint(message: &str, source: &str, marker: &str) -> Option<String> {
    let suffix = message.rsplit_once(marker)?.1.trim_start();
    let token: String = suffix
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric() || "-_.+".contains(*character))
        .take(64)
        .collect();
    (token.len() > 1 && source.to_ascii_lowercase().contains(&token)).then_some(token)
}

fn classify(stderr: &[u8], source: &str) -> DockerfileBuildFailure {
    let message = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let kind = if message.contains("error during connect")
        || message.contains("cannot connect to the docker daemon")
        || message.contains("is the docker daemon running")
        || message.contains("permission denied while trying to connect to the docker daemon")
    {
        DockerfileBuildError::Engine
    } else if message.contains("no matching distribution found for")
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
        || message.contains("failed to resolve source metadata")
        || message.contains("failed to fetch")
        || message.contains("authentication required")
        || message.contains("temporary failure in name resolution")
        || message.contains("network is unreachable")
        || message.contains("tls handshake timeout")
    {
        DockerfileBuildError::Network
    } else if message.contains("command not found")
        || message.contains("executable file not found")
        || number_after(&message, "exit code:") == Some(127)
    {
        DockerfileBuildError::MissingCommand
    } else if message.contains("permission denied")
        || number_after(&message, "exit code:") == Some(126)
    {
        DockerfileBuildError::Permission
    } else {
        DockerfileBuildError::Failed
    };
    let mut diagnostic = kind.to_string();
    if let Some(line) = number_after(&message, "dockerfile:") {
        diagnostic.push_str(&format!(" Dockerfile line {line}."));
    }
    if let Some(code) = number_after(&message, "exit code:") {
        diagnostic.push_str(&format!(" Build step exit code {code}."));
    }
    let package = match kind {
        DockerfileBuildError::PythonPackage => {
            package_hint(&message, source, "no matching distribution found for ")
                .or_else(|| package_hint(&message, source, "satisfies the requirement "))
        }
        DockerfileBuildError::OsPackage => {
            package_hint(&message, source, "unable to locate package ")
                .or_else(|| package_hint(&message, source, "unable to select packages:"))
        }
        _ => None,
    };
    if let Some(package) = package {
        diagnostic.push_str(&format!(" Unavailable package in Dockerfile: {package}."));
    }
    DockerfileBuildFailure { kind, diagnostic }
}

pub async fn build(container: &Container, context: &Path) -> Result<(), DockerfileBuildError> {
    build_detailed(container, context)
        .await
        .map_err(|failure| failure.kind)
}

pub async fn build_detailed(
    container: &Container,
    context: &Path,
) -> Result<(), DockerfileBuildFailure> {
    let source = container
        .dockerfile
        .as_deref()
        .ok_or(DockerfileBuildError::Invalid)?;
    compute::validate_dockerfile(source).map_err(|_| DockerfileBuildError::Invalid)?;
    if container.image != compute::dockerfile_image(container.id, source) {
        return Err(DockerfileBuildError::Invalid.into());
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
            Err(classify(&diagnostic, source))
        }
    })
    .await;
    match result {
        Ok(value) => value.map_err(Into::into),
        Err(_) => {
            let _ = child.kill().await;
            Err(DockerfileBuildError::Timeout.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifies_build_output_without_returning_it() {
        assert_eq!(
            classify(
                b"No matching distribution found for example-package==9.9",
                "RUN pip install example-package"
            )
            .kind,
            DockerfileBuildError::PythonPackage
        );
        assert_eq!(
            classify(
                b"ERROR: unable to select packages: example-package",
                "RUN apk add example-package"
            )
            .kind,
            DockerfileBuildError::OsPackage
        );
        let package = classify(
            b"No matching distribution found for example-package==9.9",
            "RUN pip install example-package",
        );
        assert!(
            package
                .diagnostic
                .contains("Unavailable package in Dockerfile: example-package.")
        );
        let private = classify(
            b"No matching distribution found for private-package",
            "RUN pip install example-package",
        );
        assert!(!private.diagnostic.contains("private-package"));
        assert_eq!(
            classify(b"private build details", "FROM example.test/base:1").kind,
            DockerfileBuildError::Failed
        );
        assert_eq!(
            classify(
                b"error during connect: access is denied",
                "FROM example.test/base:1"
            )
            .kind,
            DockerfileBuildError::Engine
        );
        let failure = classify(
            b"secret text\nDockerfile:7\nexit code: 127",
            "FROM example.test/base:1",
        );
        assert_eq!(failure.kind, DockerfileBuildError::MissingCommand);
        assert_eq!(
            failure.diagnostic,
            "A command used by the Dockerfile is unavailable in the selected image. Dockerfile line 7. Build step exit code 127."
        );
        assert!(!failure.diagnostic.contains("secret text"));
        assert!(
            !DockerfileBuildError::Failed
                .to_string()
                .contains("private build details")
        );
    }
}
