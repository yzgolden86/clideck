//! Application state and small, testable adapters over the M1 domain API.
use cm_core::{
    db::Database,
    model::{
        Group, PathMode, Project, ProjectFilter, TreeNode, build_project_tree,
        resolve_effective_path,
    },
    settings::{AppPaths, AppSettings},
    snippets::SnippetStore,
};
use cm_pty::external::ExternalTab;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex},
};

pub(crate) type SharedDatabase = Arc<Mutex<Database>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ItemId {
    Group(String),
    Project(String),
}

impl ItemId {
    pub fn id(&self) -> &str {
        match self {
            Self::Group(id) | Self::Project(id) => id,
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct PathInfo {
    pub healthy: bool,
    pub branch: Option<String>,
}

pub(crate) struct AppState {
    pub database: SharedDatabase,
    pub paths: AppPaths,
    pub settings: AppSettings,
    pub snippets: SnippetStore,
    pub startup_warnings: Vec<String>,
    pub groups: Vec<Group>,
    pub projects: Vec<Project>,
    pub selected: Option<String>,
    pub filter: ProjectFilter,
    /// Transient opened projects only. No history is persisted or scanned.
    pub open_ids: HashSet<String>,
    pub health: HashMap<String, PathInfo>,
    pub revision: u64,
}

impl AppState {
    pub fn load(data_dir: Option<&Path>) -> Result<Self, String> {
        let paths = AppPaths::resolve(data_dir).map_err(|e| e.to_string())?;
        let (mut settings, mut startup_warnings) = AppSettings::load_or_recover(paths.settings_path())
            .map_err(|error| error.to_string())?;
        settings.sidebar_width = settings.sidebar_width.clamp(220., 420.);
        settings.right_drawer_width = settings.right_drawer_width.clamp(250., 900.);
        settings.right_preview_width = settings.right_preview_width.clamp(320., 1100.);
        let (snippets, snippet_warnings) = SnippetStore::load_or_recover(paths.snippets_path())
            .map_err(|error| error.to_string())?;
        startup_warnings.extend(snippet_warnings);
        let database = Database::open(paths.database_path()).map_err(|e| e.to_string())?;
        let mut state = Self {
            database: Arc::new(Mutex::new(database)),
            paths,
            settings,
            snippets,
            startup_warnings,
            groups: Vec::new(),
            projects: Vec::new(),
            selected: None,
            filter: ProjectFilter::All,
            open_ids: HashSet::new(),
            health: HashMap::new(),
            revision: 0,
        };
        state.reload()?;
        Ok(state)
    }
    pub fn reload(&mut self) -> Result<(), String> {
        let db = self.database.lock().map_err(|e| e.to_string())?;
        self.groups = db.list_groups().map_err(|e| e.to_string())?;
        self.projects = db.list_projects().map_err(|e| e.to_string())?;
        self.open_ids
            .retain(|id| self.projects.iter().any(|p| &p.id == id));
        self.health
            .retain(|id, _| self.projects.iter().any(|p| &p.id == id));
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !self.projects.iter().any(|p| &p.id == id))
        {
            self.selected = None;
        }
        self.revision += 1;
        Ok(())
    }
    pub fn tree(&self, query: &str) -> Vec<TreeNode> {
        build_project_tree(
            &self.groups,
            &self.projects,
            query,
            self.filter,
            &self.open_ids,
        )
    }
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }
    pub fn path(&self, project: &Project) -> String {
        resolve_effective_path(project, &self.groups)
    }
    pub fn save_settings(&mut self, settings: AppSettings) -> Result<(), String> {
        settings
            .save(self.paths.settings_path())
            .map_err(|e| e.to_string())?;
        self.settings = settings;
        Ok(())
    }
    pub fn save_project(&mut self, project: &Project, editing: bool) -> Result<(), String> {
        {
            let mut db = self.database.lock().map_err(|e| e.to_string())?;
            if editing {
                db.update_project(project)
            } else {
                db.create_project(project)
            }
            .map_err(|e| e.to_string())?;
        }
        self.selected = Some(project.id.clone());
        self.reload()
    }
    pub fn save_group(&mut self, group: &Group, editing: bool) -> Result<(), String> {
        {
            let mut db = self.database.lock().map_err(|e| e.to_string())?;
            if editing {
                db.update_group(group)
            } else {
                db.create_group(group)
            }
            .map_err(|e| e.to_string())?;
        }
        self.reload()
    }
    pub fn pin(&mut self, id: &str) -> Result<(), String> {
        let pinned = !self.project(id).ok_or("项目不存在")?.pinned;
        self.database
            .lock()
            .map_err(|e| e.to_string())?
            .set_project_pinned(id, pinned)
            .map_err(|e| e.to_string())?;
        self.reload()
    }
    pub fn collapse(&mut self, id: &str) -> Result<(), String> {
        let collapsed = !self
            .groups
            .iter()
            .find(|g| g.id == id)
            .ok_or("分组不存在")?
            .collapsed;
        self.database
            .lock()
            .map_err(|e| e.to_string())?
            .set_group_collapsed(id, collapsed)
            .map_err(|e| e.to_string())?;
        self.reload()
    }
    pub fn delete(&mut self, item: &ItemId) -> Result<(), String> {
        {
            let mut db = self.database.lock().map_err(|e| e.to_string())?;
            match item {
                ItemId::Group(id) => db.delete_group(id),
                ItemId::Project(id) => db.delete_project(id),
            }
            .map_err(|e| e.to_string())?;
        }
        self.reload()
    }
    pub fn parent(&self, item: &ItemId) -> Option<String> {
        match item {
            ItemId::Group(id) => self
                .groups
                .iter()
                .find(|g| &g.id == id)
                .and_then(|g| g.parent_id.clone()),
            ItemId::Project(id) => self.project(id).and_then(|p| p.group_id.clone()),
        }
    }
    pub fn siblings(&self, parent: Option<&str>) -> (Vec<String>, Vec<String>) {
        (
            self.groups
                .iter()
                .filter(|g| g.parent_id.as_deref() == parent)
                .map(|g| g.id.clone())
                .collect(),
            self.projects
                .iter()
                .filter(|p| p.group_id.as_deref() == parent)
                .map(|p| p.id.clone())
                .collect(),
        )
    }
    pub fn move_item(
        &mut self,
        item: &ItemId,
        parent: Option<&str>,
        before: Option<&ItemId>,
    ) -> Result<(), String> {
        if before == Some(item) {
            return Ok(());
        }
        {
            let mut db = self.database.lock().map_err(|e| e.to_string())?;
            match item {
                ItemId::Group(id) => db.move_group(id, parent),
                ItemId::Project(id) => db.move_project(id, parent, i64::from(i32::MAX)),
            }
            .map_err(|e| e.to_string())?;
        }
        self.reload()?;
        let (mut groups, mut projects) = self.siblings(parent);
        let list = match item {
            ItemId::Group(_) => &mut groups,
            ItemId::Project(_) => &mut projects,
        };
        list.retain(|id| id != item.id());
        let index = before
            .and_then(|target| list.iter().position(|id| id == target.id()))
            .unwrap_or(list.len());
        list.insert(index, item.id().to_owned());
        self.database
            .lock()
            .map_err(|e| e.to_string())?
            .reorder_siblings(parent, &groups, &projects)
            .map_err(|e| e.to_string())?;
        self.reload()
    }
    pub fn nudge(&mut self, item: &ItemId, down: bool) -> Result<(), String> {
        let parent = self.parent(item);
        let (mut groups, mut projects) = self.siblings(parent.as_deref());
        let list = match item {
            ItemId::Group(_) => &mut groups,
            ItemId::Project(_) => &mut projects,
        };
        if let Some(index) = list.iter().position(|id| id == item.id()) {
            let next = if down {
                (index + 1).min(list.len() - 1)
            } else {
                index.saturating_sub(1)
            };
            list.swap(index, next);
        }
        self.database
            .lock()
            .map_err(|e| e.to_string())?
            .reorder_siblings(parent.as_deref(), &groups, &projects)
            .map_err(|e| e.to_string())?;
        self.reload()
    }
    pub fn descendant_projects(&self, group: &str) -> Vec<String> {
        let mut ids = HashSet::from([group.to_owned()]);
        loop {
            let old = ids.len();
            for g in &self.groups {
                if g.parent_id.as_ref().is_some_and(|p| ids.contains(p)) {
                    ids.insert(g.id.clone());
                }
            }
            if old == ids.len() {
                break;
            }
        }
        self.projects
            .iter()
            .filter(|p| p.group_id.as_ref().is_some_and(|id| ids.contains(id)))
            .map(|p| p.id.clone())
            .collect()
    }
    pub fn group_options(&self, excluding: Option<&str>) -> Vec<(String, String)> {
        let mut result = vec![(String::new(), "根级项目".into())];
        for group in &self.groups {
            let mut current = Some(group.id.as_str());
            let mut names = Vec::new();
            let mut seen = HashSet::new();
            let mut blocked = false;
            while let Some(id) = current {
                if Some(id) == excluding || !seen.insert(id) {
                    blocked = true;
                    break;
                }
                let Some(g) = self.groups.iter().find(|g| g.id == id) else {
                    break;
                };
                names.push(g.name.as_str());
                current = g.parent_id.as_deref();
            }
            if !blocked {
                names.reverse();
                result.push((group.id.clone(), names.join(" / ")));
            }
        }
        result[1..].sort_by(|a, b| a.1.cmp(&b.1));
        result
    }
}

pub(crate) fn normalize_env(text: &str) -> Result<String, String> {
    let is_json = text.trim_start().starts_with('{');
    let mut vars: BTreeMap<String, String> = if text.trim().is_empty() {
        BTreeMap::new()
    } else if is_json {
        serde_json::from_str(text).map_err(|e| format!("环境变量需要 JSON 字符串对象：{e}"))?
    } else {
        let mut vars = BTreeMap::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (key, value) = line
                .split_once('=')
                .ok_or("环境变量每行使用 KEY=VALUE，或粘贴 JSON 对象")?;
            if vars
                .insert(key.trim().to_owned(), value.to_owned())
                .is_some()
            {
                return Err(format!("重复环境变量：{}", key.trim()));
            }
        }
        vars
    };
    let mut trimmed_vars = BTreeMap::new();
    for (key, value) in vars {
        let key = key.trim().to_owned();
        if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
            return Err("环境变量名称不能为空或包含 = / NUL，值不能包含 NUL".into());
        }
        if trimmed_vars.insert(key.clone(), value).is_some() {
            return Err(format!("重复环境变量：{key}"));
        }
    }
    vars = trimmed_vars;
    // Windows environment keys are case-insensitive.
    let mut keys = HashSet::new();
    for key in vars.keys() {
        if !keys.insert(key.to_uppercase()) {
            return Err(format!("重复环境变量（忽略大小写）：{key}"));
        }
    }
    serde_json::to_string(&std::mem::take(&mut vars)).map_err(|e| e.to_string())
}

#[cfg(test)]
pub(crate) fn external_tab(
    project: &Project,
    groups: &[Group],
    settings: &AppSettings,
) -> Result<ExternalTab, String> {
    external_tab_with_projects(project, groups, std::slice::from_ref(project), settings)
}

pub(crate) fn external_tab_with_projects(
    project: &Project,
    groups: &[Group],
    projects: &[Project],
    settings: &AppSettings,
) -> Result<ExternalTab, String> {
    let path = resolve_effective_path(project, groups);
    if path.trim().is_empty() || !Path::new(&path).is_dir() {
        return Err(format!("项目目录不存在或不是文件夹：{path}"));
    }
    let mut env: HashMap<String, String> = project
        .parse_env_vars()
        .map_err(|error| format!("环境变量无效：{error}"))?
        .into_iter()
        .collect();
    if !project.linked_dirs.is_empty() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        env.insert("CLIDECK_LINKED_DIRS".into(), project.linked_dirs.join(sep));
    }
    let shared_configs = projects
        .iter()
        .map(|candidate| {
            (
                Path::new(&resolve_effective_path(candidate, groups)).to_path_buf(),
                candidate.linked_dirs.clone(),
                candidate.mount_linked_dirs,
            )
        })
        .collect::<Vec<_>>();
    cm_core::linked_dirs::sync_linked_junctions_for_shared_dir(Path::new(&path), &shared_configs)
        .map_err(|error| format!("同步关联目录挂载失败：{error}"))?;
    let shell = if project.shell.is_empty() {
        if settings.default_shell.is_empty() {
            match settings.external_terminal.as_str() {
                "pwsh" | "cmd" => settings.external_terminal.clone(),
                _ => "powershell".into(),
            }
        } else {
            settings.default_shell.clone()
        }
    } else {
        project.shell.clone()
    };
    let startup_cmd = project.build_effective_startup_cmd_for_shell(&shell);
    Ok(ExternalTab {
        title: project.name.clone(),
        cwd: Some(path.into()),
        shell: if shell == "git-bash" {
            "gitbash".into()
        } else {
            shell
        },
        startup_cmd,
        env_vars: env,
    })
}

pub(crate) fn normalize_project_path(
    project: &mut Project,
    groups: &[Group],
) -> Result<(), String> {
    if project.name.trim().is_empty() {
        project.name = Path::new(&resolve_effective_path(project, groups))
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    project.name = project.name.trim().to_owned();
    if project.name.is_empty() {
        return Err("请填写项目名称，或选择项目目录以自动命名".into());
    }
    if project.path_mode == PathMode::Inherit
        && resolve_effective_path(project, groups).trim().is_empty()
    {
        return Err("所选分组及其父级没有绑定目录，请设置分组目录或使用自定义路径".into());
    }
    project.env_vars = normalize_env(&project.env_vars)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn environment_accepts_multiline_and_rejects_wrong_types_duplicates_and_nul() {
        assert_eq!(
            normalize_env("TOKEN=a=b\nMODE=开发").unwrap(),
            r#"{"MODE":"开发","TOKEN":"a=b"}"#
        );
        for text in [
            r#"{"N":1}"#,
            "A=1\na=2",
            "NO_EQUALS",
            "=a",
            "A=\0",
            "A=1\nA=2",
        ] {
            assert!(normalize_env(text).is_err(), "{text}");
        }
    }
    #[test]
    fn portable_crud_move_sort_and_safe_group_deletion_survive_reload() {
        let temp = tempfile::tempdir().unwrap();
        let mut s = AppState::load(Some(temp.path())).unwrap();
        let g = Group::new("父组");
        s.save_group(&g, false).unwrap();
        let mut child = Group::new("子组");
        child.parent_id = Some(g.id.clone());
        s.save_group(&child, false).unwrap();
        assert!(
            s.move_item(&ItemId::Group(g.id.clone()), Some(&child.id), None)
                .is_err()
        );
        assert_eq!(s.group_options(Some(&g.id)).len(), 1);
        let mut a = Project::new("A", "C:/a");
        a.group_id = Some(child.id.clone());
        s.save_project(&a, false).unwrap();
        let b = Project::new("B", "C:/b");
        s.save_project(&b, false).unwrap();
        s.move_item(
            &ItemId::Project(b.id.clone()),
            Some(&child.id),
            Some(&ItemId::Project(a.id.clone())),
        )
        .unwrap();
        assert_eq!(s.siblings(Some(&child.id)).1, [b.id.clone(), a.id.clone()]);
        s.nudge(&ItemId::Project(b.id.clone()), true).unwrap();
        assert_eq!(s.siblings(Some(&child.id)).1, [a.id.clone(), b.id.clone()]);
        s.delete(&ItemId::Group(child.id)).unwrap();
        assert_eq!(s.project(&a.id).unwrap().group_id, Some(g.id));
        drop(s);
        let s = AppState::load(Some(temp.path())).unwrap();
        assert_eq!(s.projects.len(), 2);
    }
    #[test]
    fn inherited_launch_uses_ancestor_path_project_override_and_command_precedence() {
        let temp = tempfile::tempdir().unwrap();
        let mut g = Group::new("Root");
        g.bound_path = temp.path().to_string_lossy().into_owned();
        let mut p = Project::new("", "");
        p.path_mode = PathMode::Inherit;
        p.group_id = Some(g.id.clone());
        p.cli_tool = "codex".into();
        p.cli_args = "--help".into();
        p.shell = "cmd".into();
        p.env_vars = "MODE=test".into();
        normalize_project_path(&mut p, &[g.clone()]).unwrap();
        assert!(!p.name.is_empty());
        let settings = AppSettings::default();
        let tab = external_tab(&p, &[g.clone()], &settings).unwrap();
        assert_eq!(tab.shell, "cmd");
        assert_eq!(tab.startup_cmd.as_deref(), Some("codex --help"));
        assert_eq!(tab.env_vars["MODE"], "test");
        p.startup_cmd = "echo own".into();
        assert_eq!(
            external_tab(&p, &[g], &settings)
                .unwrap()
                .startup_cmd
                .as_deref(),
            Some("echo own")
        );
    }
    #[test]
    fn unspecified_shell_is_resolved_before_building_interactive_launch_arguments() {
        let temp = tempfile::tempdir().unwrap();
        let p = Project::new("Shell", temp.path().to_string_lossy());
        let mut settings = AppSettings::default();
        let tab = external_tab(&p, &[], &settings).unwrap();
        assert_eq!(tab.shell, "powershell");
        let spec = cm_pty::shell::build_shell_launch(
            &tab.shell,
            tab.cwd.as_deref(),
            Some("codex"),
            &tab.env_vars,
        )
        .unwrap();
        assert!(spec.args.contains(&"-NoExit".to_owned()));
        settings.external_terminal = "cmd".into();
        assert_eq!(external_tab(&p, &[], &settings).unwrap().shell, "cmd");
    }

    #[test]
    fn json_backup_restores_complete_workspace_and_invalid_data_is_atomic() {
        let temp = tempfile::tempdir().unwrap();
        let mut state = AppState::load(Some(temp.path())).unwrap();
        let group = Group::new("Backup");
        state.save_group(&group, false).unwrap();
        let mut project = Project::new("CLI", "C:/original");
        project.group_id = Some(group.id.clone());
        project.cli_tool = "codex".into();
        project.env_vars = r#"{"LANG":"zh"}"#.into();
        state.save_project(&project, false).unwrap();
        let backup = state.database.lock().unwrap().export_json().unwrap();
        state.delete(&ItemId::Project(project.id.clone())).unwrap();
        {
            let mut db = state.database.lock().unwrap();
            db.import_json(&backup).unwrap();
        }
        state.reload().unwrap();
        assert_eq!(state.project(&project.id).unwrap(), &project);
        let before = state.database.lock().unwrap().export_json().unwrap();
        assert!(
            state
                .database
                .lock()
                .unwrap()
                .import_json("{\"version\":99,\"groups\":[],\"projects\":[]}")
                .is_err()
        );
        assert_eq!(
            state.database.lock().unwrap().export_json().unwrap(),
            before
        );
    }

    #[test]
    fn legacy_sqlite_migration_refreshes_the_visible_project_tree() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("cli-manager.db");
        let connection = rusqlite::Connection::open(&source).unwrap();
        connection.execute_batch("CREATE TABLE groups(id TEXT,name TEXT,parent_id TEXT,sort_order INTEGER,icon TEXT,color TEXT,bound_path TEXT,collapsed INTEGER,created_at TEXT); CREATE TABLE projects(id TEXT,name TEXT,path TEXT,path_mode TEXT,group_id TEXT,sort_order INTEGER,cli_tool TEXT,cli_args TEXT,startup_cmd TEXT,shell TEXT,env_vars TEXT,icon TEXT,color TEXT,pinned INTEGER,created_at TEXT,updated_at TEXT,environment_type TEXT,group_name TEXT); INSERT INTO groups VALUES('g','Imported',NULL,0,'','','',0,'now'); INSERT INTO projects VALUES('p','Codex','C:/code','custom','g',0,'codex','','','','{}','','',1,'now','now','local','Imported');").unwrap();
        drop(connection);
        let mut state = AppState::load(Some(&temp.path().join("portable"))).unwrap();
        let report = state.database.lock().unwrap().import_v1(&source).unwrap();
        state.reload().unwrap();
        assert_eq!(report.imported_groups, 1);
        assert_eq!(report.imported_projects, 1);
        assert!(
            matches!(state.tree("codex").as_slice(),[TreeNode::Group{children,..}] if matches!(children.as_slice(),[TreeNode::Project{project}] if project.name=="Codex"))
        );
    }
}
