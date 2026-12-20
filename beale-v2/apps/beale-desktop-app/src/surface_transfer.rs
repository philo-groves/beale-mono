//! Explicit client-side surface portability through the authenticated app-server API.
use crate::State;
use beale_contracts::surfaces as wire;
use rune::{FileDialogOptions, Tx};
use std::{path::PathBuf, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;
struct PartialFile(PathBuf);
impl Drop for PartialFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
pub(crate) fn export(state: &mut State, tx: &mut Tx) {
    choose(state, tx, false)
}
pub(crate) fn import_copy(state: &mut State, tx: &mut Tx) {
    choose(state, tx, true)
}
fn choose(state: &mut State, tx: &mut Tx, import: bool) {
    if state.workspace_save_busy.is_some() || state.workspace_surface_loading {
        return;
    }
    let Some(id) = state.workspace_id else { return };
    let options = FileDialogOptions {
        title: if import {
            "Import Surface Map Copy"
        } else {
            "Export Surface Map"
        }
        .into(),
        file_name: (!import).then(|| "surfaces.beale".into()),
        ..Default::default()
    }
    .filter("Beale surface map", &["beale"]);
    let callback = move |state: &mut State,
                         result: Result<Option<PathBuf>, rune::FileDialogError>,
                         _: &mut Tx| {
        if state.workspace_id != Some(id) || state.workspace_save_busy.is_some() {
            return;
        }
        match result {
            Ok(Some(path)) => start(state, id, path, import),
            Ok(None) => {}
            Err(_) => state.workspace_save_error = "Could not open file chooser.".into(),
        }
    };
    if import {
        tx.open_file(options, callback)
    } else {
        tx.save_file(options, callback)
    }
}
fn start(state: &mut State, id: Uuid, path: PathBuf, import: bool) {
    let Some(handle) = crate::AUTH_HANDLE.get().cloned() else {
        return;
    };
    state.workspace_save_busy = Some(crate::workspace_view::WorkspaceTab::Surfaces);
    state.workspace_save_error.clear();
    state.workspace_save_message = if import {
        "Importing surface map…"
    } else {
        "Exporting surface map…"
    }
    .into();
    std::thread::spawn(move || {
        let result = (|| {
            let addr = crate::connection::configured_addr()
                .map_err(|_| "Invalid app-server address".to_owned())?;
            let client = crate::workspaces::client()?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Transfer runtime unavailable".to_owned())?;
            runtime.block_on(async{
                let token=crate::provider_auth::authenticated_token(&client,addr).await?;
                if import{
                    let file=tokio::fs::File::open(path).await.map_err(|_|"Could not read export file".to_owned())?;
                    let stream=futures_util::stream::try_unfold(file,|mut file|async move{let mut bytes=vec![0;65_536];let n=file.read(&mut bytes).await?;bytes.truncate(n);Ok::<_,std::io::Error>((n>0).then_some((bytes,file)))});
                    let response=client.post(format!("http://{addr}{}?fork=true",wire::IMPORT_PATH.replace("{id}",&id.to_string()))).bearer_auth(token).header(reqwest::header::CONTENT_TYPE,"application/vnd.beale.surfaces").body(reqwest::Body::wrap_stream(stream)).timeout(Duration::from_secs(600)).send().await.map_err(|_|"Surface import interrupted; check the workspace before retrying".to_owned())?;
                    if !response.status().is_success(){return Err(format!("Surface import failed ({}). Import requires an empty workspace and a valid export.",response.status()))}Ok(())
                }else{
                    let mut response=client.get(format!("http://{addr}{}",wire::EXPORT_PATH.replace("{id}",&id.to_string()))).bearer_auth(token).timeout(Duration::from_secs(600)).send().await.map_err(|_|"Surface export unavailable".to_owned())?;
                    if !response.status().is_success()||response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|s|s.to_str().ok())!=Some("application/vnd.beale.surfaces"){return Err("Surface export failed".into())}
                    let temporary=path.with_file_name(format!(".surface-export-{}.tmp",Uuid::new_v4()));let _cleanup=PartialFile(temporary.clone());let mut file=tokio::fs::OpenOptions::new().create_new(true).write(true).open(&temporary).await.map_err(|_|"Could not create export file".to_owned())?;
                    #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;file.set_permissions(std::fs::Permissions::from_mode(0o600)).await.map_err(|_|"Could not protect export file".to_owned())?;}
                    let mut length=0u64;while let Some(chunk)=response.chunk().await.map_err(|_|"Surface export interrupted".to_owned())?{length+=chunk.len() as u64;if length>8_000_000_000{return Err("Surface export exceeds file bound".into())}file.write_all(&chunk).await.map_err(|_|"Could not write export file".to_owned())?;}
                    file.sync_all().await.map_err(|_|"Could not sync export file".to_owned())?;drop(file);verify_export(&temporary)?;tokio::fs::rename(&temporary,path).await.map_err(|_|"Could not finalize export file".to_owned())?;Ok(())
                }
            })
        })();
        handle.update(move|state,_|{if state.workspace_id!=Some(id){return}state.workspace_save_busy=None;match result{Ok(())=>{if import{crate::start_workspace_details(state,id);}else{state.workspace_save_message="Surface map exported. Evidence references are included; external artifact files remain separate.".into();}},Err(error)=>{state.workspace_save_error=error;state.workspace_save_message.clear();}}});
    });
}

fn verify_export(path: &std::path::Path) -> Result<(), String> {
    use prost::Message;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::io::BufReader::new(
        std::fs::File::open(path).map_err(|_| "Could not verify export".to_owned())?,
    );
    let mut hash = Sha256::new();
    let mut first = true;
    loop {
        let mut length = [0; 4];
        file.read_exact(&mut length)
            .map_err(|_| "Export is truncated".to_owned())?;
        let size = u32::from_be_bytes(length) as usize;
        if size == 0 || size > wire::MAX_TRANSFER_FRAME {
            return Err("Invalid export frame".into());
        }
        let mut bytes = vec![0; size];
        file.read_exact(&mut bytes)
            .map_err(|_| "Export is truncated".to_owned())?;
        let frame = wire::TransferFrame::decode(bytes.as_slice())
            .map_err(|_| "Invalid export frame".to_owned())?;
        if first {
            if frame.header.as_ref().is_none_or(|h| h.version != 1) {
                return Err("Invalid export header".into());
            }
            first = false;
        }
        if !frame.final_sha256.is_empty() {
            if frame.final_sha256 != hash.finalize().to_vec() {
                return Err("Export checksum mismatch".into());
            }
            let mut extra = [0];
            if file
                .read(&mut extra)
                .map_err(|_| "Could not verify export".to_owned())?
                != 0
            {
                return Err("Unexpected export trailing data".into());
            }
            return Ok(());
        }
        hash.update(length);
        hash.update(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;
    use sha2::{Digest, Sha256};
    #[test]
    fn downloaded_exports_require_a_complete_matching_checksum() {
        let path =
            std::env::temp_dir().join(format!("beale-export-example-{}.beale", Uuid::new_v4()));
        let header = wire::TransferFrame {
            header: Some(wire::TransferHeader {
                version: 1,
                workspace_id: "example-workspace".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec();
        let mut bytes = (header.len() as u32).to_be_bytes().to_vec();
        bytes.extend(header);
        let footer = wire::TransferFrame {
            final_sha256: Sha256::digest(&bytes).to_vec(),
            ..Default::default()
        }
        .encode_to_vec();
        bytes.extend((footer.len() as u32).to_be_bytes());
        bytes.extend(footer);
        std::fs::write(&path, &bytes).unwrap();
        assert!(verify_export(&path).is_ok());
        bytes.pop();
        std::fs::write(&path, &bytes).unwrap();
        assert!(verify_export(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
