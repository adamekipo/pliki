use super::link;
use serde_json::Value;
use std::path::Path;

// Antigravity uses a VS Code file URI as a workspace key. Match it against
// the project resources, since the desktop link requires a project ID.
fn workspace(dir: &str) -> String {
    let mut path = dir.replace('\\', "/");
    if path.as_bytes().get(1) == Some(&b':') {
        path[..1].make_ascii_lowercase();
    }
    let prefix = if path.starts_with("//") {
        "file:"
    } else {
        "file:///"
    };
    link(prefix, &path).replace("%2F", "/")
}

fn project_id(project: &Value, uri: &str) -> Option<String> {
    let resources = project["projectResources"]["resources"].as_array()?;
    let matches = resources.iter().any(|resource| {
        let folder = resource.get("gitFolder").unwrap_or(resource);
        folder["folderUri"].as_str().is_some_and(|s| {
            s.trim_end_matches('/')
                .eq_ignore_ascii_case(uri.trim_end_matches('/'))
        })
    });
    let id = project["id"].as_str()?;
    (matches && !id.is_empty()).then(|| id.to_owned())
}

fn project(root: &Path, dir: &Path) -> Option<String> {
    use std::fs;
    use std::io::Write;
    use windows::Win32::System::Com::CoCreateGuid;

    // Serialize double clicks and never overwrite an existing project.
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().ok()?;
    let uri = workspace(dir.to_str()?);
    let mut found = None;
    fs::create_dir_all(root).ok()?;
    for entry in fs::read_dir(root).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "json") || !entry.file_type().ok()?.is_file() {
            continue;
        }
        let data = fs::read(path).ok()?;
        let project = serde_json::from_slice(&data).ok()?;
        if let Some(id) = project_id(&project, &uri) {
            // Prefer a single-folder project over a shared workspace.
            if project["projectResources"]["resources"].as_array()?.len() == 1 {
                return Some(id);
            }
            if found.is_some() {
                return None;
            }
            found = Some(id);
        }
    }
    if found.is_some() {
        return found;
    }
    if !dir.is_dir() {
        return None;
    }
    let id = format!("{:?}", unsafe { CoCreateGuid() }.ok()?).to_ascii_lowercase();
    let data = serde_json::json!({
        "id": id,
        "name": dir.file_name().unwrap_or(dir.as_os_str()).to_str()?,
        "projectResources": {"resources": [{"folderUri": uri}]}
    });
    let tmp = root.join(format!("{id}.tmp"));
    let mut file = fs::File::create_new(&tmp).ok()?;
    let result = file.write_all(data.to_string().as_bytes());
    drop(file);
    if result
        .and_then(|_| fs::rename(&tmp, root.join(format!("{id}.json"))))
        .is_err()
    {
        let _ = fs::remove_file(tmp);
        return None;
    }
    Some(id)
}

pub(super) fn open(dir: &str) -> Option<String> {
    let root = std::env::home_dir()?.join(".gemini/config/projects");
    let id = project(&root, Path::new(dir))?;
    Some(link("antigravity://open?project=", &id))
}

#[test]
#[ignore = "requires EXPLORER_TEST_ROOT from test_workspace.ps1"]
fn creates_once_without_grants() {
    let base = std::path::PathBuf::from(std::env::var_os("EXPLORER_TEST_ROOT").unwrap());
    assert!(base.join(".explorer-test-workspace").is_file());
    let root = base.join("test-projects");
    let dir = base.join("Pusty folder");
    let id = project(&root, &dir).unwrap();
    assert_eq!(project(&root, &dir), Some(id.clone()));
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    let json = std::fs::read(root.join(format!("{id}.json"))).unwrap();
    let value: Value = serde_json::from_slice(&json).unwrap();
    assert!(value.get("permissionGrants").is_none());
    assert_eq!(value["name"], "Pusty folder");
}

#[test]
fn workspace_links() {
    let uri = workspace(r"C:\Zażółć & #100%");
    assert_eq!(
        uri,
        "file:///c%3A/Za%C5%BC%C3%B3%C5%82%C4%87%20%26%20%23100%25"
    );
    assert_eq!(workspace(r"C:\"), "file:///c%3A/");
    assert_eq!(workspace(r"\\server\share"), "file://server/share");
    for resource in [
        serde_json::json!({"folderUri":uri}),
        serde_json::json!({"gitFolder":{"folderUri":uri}}),
    ] {
        let project = serde_json::json!({"id":"abc","projectResources":{"resources":[resource]}});
        assert_eq!(project_id(&project, &uri).as_deref(), Some("abc"));
        assert_eq!(project_id(&project, &workspace(r"C:\Other")), None);
    }
}
