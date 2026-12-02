//! App-server-owned Hive inventory contracts.
pub(crate) use beale_contracts::compute::{
    Cluster, ClusterUsage, Container, ContainerEngine, Edit, Inventory, LOCAL_HOST, LOCAL_ONLY,
    Member, MemberId, WorkspaceScope,
};

pub(crate) async fn request(
    mutation: Option<beale_contracts::compute::Mutation>,
) -> Result<beale_contracts::compute::Snapshot, String> {
    use beale_contracts::compute::*;
    let (client, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let request = match mutation {
        Some(mutation) => client
            .post(format!("{base}{INVENTORY_EDIT_PATH}"))
            .json(&mutation),
        None => client.get(format!("{base}{INVENTORY_PATH}")),
    };
    let response = request
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Could not reach the app server.".to_owned())?;
    if response.status() == reqwest::StatusCode::CONFLICT {
        return Err("Inventory changed. Reopen this view before saving again.".into());
    }
    if response.status() == reqwest::StatusCode::BAD_REQUEST {
        return Err("The app server rejected this inventory edit.".into());
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err("Could not load or save Hive inventory.".into());
    }
    serde_json::from_slice(
        &crate::fleet_connection::read_limited(response, MAX_INVENTORY_BYTES + 1024).await?,
    )
    .map_err(|_| "Invalid Hive inventory response.".into())
}
