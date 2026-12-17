//! Mutations serialize the entire read/modify/write sequence for roles.json.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

static EDIT: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Default)]
pub(super) struct RolesData {
    pub roles: Vec<String>,
    pub assignments: HashMap<String, String>,
}

fn path() -> std::path::PathBuf {
    crate::profile::root().join("roles.json")
}

pub(super) fn read() -> RolesData {
    crate::persistence::read_collection(&path(), "roles").unwrap_or_default()
}

pub(super) fn change(edit: impl FnOnce(&mut RolesData)) -> Result<(), String> {
    let _guard = EDIT.lock().map_err(|_| "roles".to_owned())?;
    crate::persistence::update_collection(&path(), "roles", |data| {
        edit(data);
        Ok(())
    })?;
    Ok(())
}

pub(super) fn merge_imported(rows: Vec<(String, String)>) -> Result<(), String> {
    change(|data| {
        for (id, name) in rows {
            if data.assignments.contains_key(&id) {
                continue;
            }
            if !data.roles.contains(&name) {
                data.roles.push(name.clone());
            }
            data.assignments.insert(id, name);
        }
    })
}
