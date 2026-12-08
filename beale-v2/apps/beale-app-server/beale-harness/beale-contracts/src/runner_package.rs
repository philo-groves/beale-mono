//! Versioned guest artifacts and explicit image/runtime compatibility checks.
use crate::runner::{Architecture, GuestOs, VERSION, Version};
use serde::{Deserialize, Serialize};
pub const RUNNER_VERSION: &str = "0.1.0";
/// Version of the harness CLI/bootstrap-file launch contract, independent of
/// the guest WebSocket protocol and crate version.
pub const LAUNCH_PROTOCOL: u32 = 2;
pub const TARGETS: &[&str] = &[
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub launch_protocol: u32,
    pub runner_version: String,
    pub protocol: Version,
    pub target: String,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImagePlatform {
    pub os: GuestOs,
    pub architecture: Architecture,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectedImage {
    pub image_id: String,
    pub platform: ImagePlatform,
}
impl InspectedImage {
    /// Docker/Podman image inspect output for exactly one selected image.
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        #[derive(Deserialize)]
        struct Image {
            #[serde(rename = "Id", alias = "ID", alias = "id")]
            id: String,
            #[serde(rename = "Os", alias = "OS", alias = "os")]
            os: String,
            #[serde(rename = "Architecture", alias = "architecture")]
            architecture: String,
        }
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("image inspection exceeds limit");
        }
        let mut images: Vec<Image> =
            serde_json::from_slice(bytes).map_err(|_| "invalid image inspection")?;
        if images.len() != 1 {
            return Err("inspect exactly one selected image");
        }
        let image = images.pop().ok_or("missing image inspection")?;
        if !image
            .id
            .strip_prefix("sha256:")
            .is_some_and(crate::plugins::digest)
        {
            return Err("immutable image digest required");
        }
        let os = match image.os.as_str() {
            "linux" => GuestOs::Linux,
            "windows" => GuestOs::Windows,
            _ => return Err("unsupported container OS"),
        };
        let architecture = match image.architecture.as_str() {
            "amd64" | "x86_64" => Architecture::X86_64,
            "arm64" | "aarch64" => Architecture::Aarch64,
            _ => return Err("unsupported container architecture"),
        };
        Ok(Self {
            image_id: image.id,
            platform: ImagePlatform { os, architecture },
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeProbe {
    pub launch_protocol: u32,
    pub protocol: Version,
    pub runner_version: String,
    pub os: GuestOs,
    pub architecture: Architecture,
    pub bash: bool,
    #[serde(default)]
    pub sh: bool,
    #[serde(default)]
    pub zsh: bool,
    #[serde(default)]
    pub default_shell: Option<String>,
    pub powershell: bool,
}
pub fn platform(target: &str) -> Result<ImagePlatform, &'static str> {
    let (os, architecture) = match target {
        "x86_64-pc-windows-msvc" => (GuestOs::Windows, Architecture::X86_64),
        "x86_64-unknown-linux-musl" => (GuestOs::Linux, Architecture::X86_64),
        "aarch64-unknown-linux-musl" => (GuestOs::Linux, Architecture::Aarch64),
        "x86_64-apple-darwin" => (GuestOs::Macos, Architecture::X86_64),
        "aarch64-apple-darwin" => (GuestOs::Macos, Architecture::Aarch64),
        _ => return Err("unsupported guest binary target"),
    };
    Ok(ImagePlatform { os, architecture })
}
impl Package {
    pub fn validate(&self) -> Result<(), &'static str> {
        let target = platform(&self.target)?;
        let filename = format!(
            "beale-guest-runner-{}-{}{}",
            self.runner_version,
            self.target,
            if target.os == GuestOs::Windows {
                ".exe"
            } else {
                ""
            }
        );
        if self.launch_protocol != LAUNCH_PROTOCOL {
            return Err("guest package launch protocol mismatch");
        }
        if self.protocol != VERSION {
            return Err("guest package runner protocol mismatch");
        }
        if self.runner_version != RUNNER_VERSION {
            return Err("guest package runner version mismatch");
        }
        if self.filename != filename {
            return Err("guest package binary filename mismatch");
        }
        if !crate::plugins::digest(&self.sha256) {
            return Err("guest package digest is invalid");
        }
        if self.size == 0 || self.size > 256 * 1024 * 1024 {
            return Err("guest package binary size is invalid");
        }
        Ok(())
    }
    /// `image` is the selected immutable image's inspected OCI platform; `probe`
    /// is obtained by running this binary's --probe inside that same image.
    /// Tags and distribution names alone never establish compatibility.
    pub fn check_image(
        &self,
        image: &ImagePlatform,
        probe: &RuntimeProbe,
    ) -> Result<(), &'static str> {
        self.validate()?;
        let target = platform(&self.target)?;
        if image.os == GuestOs::Macos
            || target != *image
            || probe.os != image.os
            || probe.architecture != image.architecture
        {
            return Err("container OS or architecture does not match runner");
        }
        if probe.launch_protocol != self.launch_protocol
            || probe.protocol != self.protocol
            || probe.runner_version != self.runner_version
        {
            return Err("container probe version mismatch");
        }
        if (image.os == GuestOs::Linux && !probe.bash && !probe.sh && !probe.zsh)
            || (image.os == GuestOs::Windows && !probe.powershell)
        {
            return Err("selected container image is missing the required shell");
        }
        if image.os == GuestOs::Linux && !probe.bash && !probe.sh && probe.default_shell.is_none() {
            return Err("selected container image did not report its zsh path");
        }
        if image.os == GuestOs::Linux
            && let Some(default) = &probe.default_shell
        {
            let valid = default.starts_with('/')
                && !default.split('/').any(|part| part == "..")
                && match default.rsplit('/').next() {
                    Some("bash") => probe.bash,
                    Some("sh") => probe.sh,
                    Some("zsh") => probe.zsh,
                    _ => false,
                };
            if !valid {
                return Err("selected container image reported an invalid default shell");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_image_inspection_is_immutable_and_unambiguous() {
        let image = serde_json::json!([{"Id":format!("sha256:{}","a".repeat(64)),"Os":"linux","Architecture":"amd64","Config":{}}]);
        let inspected = InspectedImage::decode(&serde_json::to_vec(&image).unwrap()).unwrap();
        assert_eq!(inspected.platform.os, GuestOs::Linux);
        for invalid in [
            serde_json::json!([]),
            serde_json::json!([image[0], image[0]]),
            serde_json::json!([{"Id":"example:latest","Os":"linux","Architecture":"amd64"}]),
        ] {
            assert!(InspectedImage::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
        }
    }
    #[test]
    fn image_compatibility_requires_platform_shell_and_exact_versions() {
        let package = Package {
            launch_protocol: LAUNCH_PROTOCOL,
            runner_version: RUNNER_VERSION.into(),
            protocol: VERSION,
            target: "x86_64-unknown-linux-musl".into(),
            filename: format!("beale-guest-runner-{RUNNER_VERSION}-x86_64-unknown-linux-musl"),
            sha256: "a".repeat(64),
            size: 1,
        };
        let image = ImagePlatform {
            os: GuestOs::Linux,
            architecture: Architecture::X86_64,
        };
        let mut probe = RuntimeProbe {
            launch_protocol: LAUNCH_PROTOCOL,
            protocol: VERSION,
            runner_version: RUNNER_VERSION.into(),
            os: image.os,
            architecture: image.architecture,
            bash: false,
            sh: false,
            zsh: false,
            default_shell: None,
            powershell: false,
        };
        assert!(package.check_image(&image, &probe).is_err());
        probe.bash = true;
        package.check_image(&image, &probe).unwrap();
        probe.bash = false;
        probe.sh = true;
        package.check_image(&image, &probe).unwrap();
        let mut stale = package.clone();
        stale.protocol.minor += 1;
        assert_eq!(
            stale.validate(),
            Err("guest package runner protocol mismatch")
        );
        stale = package.clone();
        stale.launch_protocol += 1;
        assert_eq!(
            stale.validate(),
            Err("guest package launch protocol mismatch")
        );
        probe.sh = false;
        probe.zsh = true;
        probe.default_shell = Some("/usr/bin/zsh".into());
        package.check_image(&image, &probe).unwrap();
        probe.default_shell = Some("/usr/bin/fish".into());
        assert!(package.check_image(&image, &probe).is_err());
        probe.default_shell = Some("/usr/bin/zsh".into());
        probe.bash = true;
        probe.launch_protocol += 1;
        assert!(package.check_image(&image, &probe).is_err());
        probe.launch_protocol = LAUNCH_PROTOCOL;
        let mut legacy = serde_json::to_value(&package).unwrap();
        legacy.as_object_mut().unwrap().remove("launch_protocol");
        assert!(serde_json::from_value::<Package>(legacy).is_err());
        probe.architecture = Architecture::Aarch64;
        assert!(package.check_image(&image, &probe).is_err());
        probe.architecture = image.architecture;
        probe.protocol.minor += 1;
        assert!(package.check_image(&image, &probe).is_err());
        assert!(platform("x86_64-unknown-linux-gnu").is_err());
        for target in TARGETS {
            platform(target).unwrap();
        }
    }
}
