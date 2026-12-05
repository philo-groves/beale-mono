//! Operator-owned Dockerfile build check shared by inventory submission and guest launch.
use beale_contracts::compute::{self, Container, ContainerEngine};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt};

async fn read_tail<R: AsyncRead + Unpin>(stream: &mut R) -> std::io::Result<Vec<u8>> {
    let mut tail = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let count = stream.read(&mut chunk).await?;
        if count == 0 {
            break;
        }
        tail.extend_from_slice(&chunk[..count]);
        if tail.len() > 32 * 1024 {
            tail.drain(..tail.len() - 32 * 1024);
        }
    }
    Ok(tail)
}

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
    ImageAccess,
    DownloadHttp,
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
            Self::ImageAccess => "A Dockerfile image cannot be pulled anonymously or its tag is unavailable.",
            Self::DownloadHttp => "A Dockerfile download returned an HTTP error.",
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

fn apk_package_hints(message: &str, source: &str) -> Vec<String> {
    let source = source.to_ascii_lowercase();
    let mut packages = Vec::new();
    for line in message.lines() {
        let Some((prefix, _)) = line.split_once(" (no such package)") else {
            continue;
        };
        let Some(token) = prefix.split_whitespace().last() else {
            continue;
        };
        if token.len() > 1
            && token.len() <= 64
            && token
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "-_.+".contains(character))
            && source.contains(token)
            && !packages.iter().any(|item| item == token)
        {
            packages.push(token.to_owned());
            if packages.len() == 4 {
                break;
            }
        }
    }
    packages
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
        || message.contains("(no such package)")
    {
        DockerfileBuildError::OsPackage
    } else if message.contains("copy failed")
        || message.contains("failed to calculate checksum")
        || message.contains("no such file or directory") && message.contains("copy")
    {
        DockerfileBuildError::MissingContextFile
    } else if message.contains("failed to fetch anonymous token")
        || message.contains("pull access denied")
        || message.contains("manifest unknown")
        || message.contains("repository does not exist")
        || message.contains("requested access to the resource is denied")
        || (message.contains("failed to resolve source metadata") && message.contains("not found"))
        || (message.contains("load metadata for")
            && (message.contains("403 forbidden") || message.contains("401 unauthorized")))
    {
        DockerfileBuildError::ImageAccess
    } else if message.contains("curl: (22)")
        || message.contains("the requested url returned error:")
        || (number_after(&message, "exit code:") == Some(22)
            && source.to_ascii_lowercase().contains("curl"))
    {
        DockerfileBuildError::DownloadHttp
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
    if kind == DockerfileBuildError::ImageAccess {
        if message.contains("403 forbidden") {
            diagnostic.push_str(" Registry returned 403 Forbidden.");
        } else if message.contains("401 unauthorized") {
            diagnostic.push_str(" Registry returned 401 Unauthorized.");
        } else if message.contains("manifest unknown") {
            diagnostic.push_str(" Registry did not find the requested tag.");
        }
    }
    if kind == DockerfileBuildError::DownloadHttp {
        if let Some(status) = number_after(&message, "the requested url returned error:")
            && (400..=599).contains(&status)
        {
            diagnostic.push_str(&format!(" Download returned HTTP {status}."));
        }
    }
    let packages = match kind {
        DockerfileBuildError::PythonPackage => {
            package_hint(&message, source, "no matching distribution found for ")
                .or_else(|| package_hint(&message, source, "satisfies the requirement "))
                .into_iter()
                .collect::<Vec<_>>()
        }
        DockerfileBuildError::OsPackage => {
            let hints = apk_package_hints(&message, source);
            if hints.is_empty() {
                package_hint(&message, source, "unable to locate package ")
                    .or_else(|| package_hint(&message, source, "unable to select packages:"))
                    .into_iter()
                    .collect()
            } else {
                hints
            }
        }
        _ => Vec::new(),
    };
    if !packages.is_empty() {
        diagnostic.push_str(&format!(
            " Unavailable packages in Dockerfile: {}.",
            packages.join(", ")
        ));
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
    command.current_dir(context).arg("build");
    if container.engine == ContainerEngine::Docker {
        command.arg("--progress=plain");
    }
    command
        .args(["--file", "Dockerfile", "--tag", &container.image, "."])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| DockerfileBuildError::Engine)?;
    let mut stdout = child.stdout.take().ok_or(DockerfileBuildError::Engine)?;
    let mut stderr = child.stderr.take().ok_or(DockerfileBuildError::Engine)?;
    let result = tokio::time::timeout(Duration::from_secs(600), async {
        let (stdout_tail, stderr_tail) =
            tokio::try_join!(read_tail(&mut stdout), read_tail(&mut stderr))
                .map_err(|_| DockerfileBuildError::Failed)?;
        let status = child
            .wait()
            .await
            .map_err(|_| DockerfileBuildError::Failed)?;
        if status.success() {
            Ok(())
        } else {
            let mut diagnostic = stdout_tail;
            diagnostic.extend_from_slice(&stderr_tail);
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
        let alpine = classify(
            b"#5 1.067 ERROR: unable to select packages:\n#5 1.067   example-package (no such package):\nDockerfile:2\nexit code: 1",
            "FROM alpine:3.21\nRUN apk add --no-cache example-package",
        );
        assert_eq!(alpine.kind, DockerfileBuildError::OsPackage);
        assert!(
            alpine
                .diagnostic
                .contains("Unavailable packages in Dockerfile: example-package.")
        );
        assert!(!alpine.diagnostic.contains("#5"));
        let multiple = classify(
            b"ERROR: unable to select packages:\n#5 1.0 example-one (no such package):\n#5 1.0 example-two (no such package):",
            "RUN apk add example-one example-two",
        );
        assert!(multiple.diagnostic.contains("example-one, example-two"));
        let package = classify(
            b"No matching distribution found for example-package==9.9",
            "RUN pip install example-package",
        );
        assert!(
            package
                .diagnostic
                .contains("Unavailable packages in Dockerfile: example-package.")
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
        let image_access = classify(
            b"failed to authorize: failed to fetch anonymous token: 403 Forbidden\nDockerfile:1",
            "FROM ghcr.io/example-org/example-tool:latest AS tool\nFROM alpine:3.21",
        );
        assert_eq!(image_access.kind, DockerfileBuildError::ImageAccess);
        assert!(image_access.diagnostic.contains("403 Forbidden"));
        assert!(!image_access.diagnostic.contains("ghcr.io"));
        let missing_tag = classify(
            b"failed to resolve source metadata for registry.example.test/tool:missing: not found\nDockerfile:1",
            "FROM registry.example.test/tool:missing",
        );
        assert_eq!(missing_tag.kind, DockerfileBuildError::ImageAccess);
        let download = classify(
            b"curl: (22) The requested URL returned error: 404\nDockerfile:30\nexit code: 22\nsecret response body",
            "FROM alpine:3.20\nRUN curl -fsSL https://downloads.example.test/tool -o /tmp/tool",
        );
        assert_eq!(download.kind, DockerfileBuildError::DownloadHttp);
        assert!(download.diagnostic.contains("HTTP 404"));
        assert!(!download.diagnostic.contains("downloads.example.test"));
        assert!(!download.diagnostic.contains("secret response body"));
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
