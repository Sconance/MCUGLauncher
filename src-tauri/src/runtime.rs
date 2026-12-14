//! 桌面内核运行时状态、资源修订号和操作计划。

use crate::model::*;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug)]
pub struct PlanRecord {
    pub kind: String,
    pub target_id: String,
    pub target_revision: u64,
    pub fingerprint: [u8; 32],
    pub expires_at: OffsetDateTime,
}
#[derive(Clone, Copy, Debug)]
pub enum StateResource {
    Overview,
    Settings,
    Accounts,
    Instances,
    InstanceMods,
    Servers,
    Bookmarks,
    Tasks,
    GameSessions,
    Community,
}

pub struct ResourceRevisions {
    pub overview: u64,
    pub settings: u64,
    pub accounts: u64,
    pub instances: u64,
    pub instance_mods: u64,
    pub servers: u64,
    pub bookmarks: u64,
    pub tasks: u64,
    pub game_sessions: u64,
    pub community: u64,
}

impl Default for ResourceRevisions {
    fn default() -> Self {
        Self {
            overview: 1,
            settings: 1,
            accounts: 1,
            instances: 1,
            instance_mods: 1,
            servers: 1,
            bookmarks: 1,
            tasks: 1,
            game_sessions: 1,
            community: 1,
        }
    }
}

pub struct Data {
    pub epoch: String,
    log: std::collections::VecDeque<String>,
    pub revisions: ResourceRevisions,
    pub state: BackendState,
    pub names: std::collections::BTreeMap<String, String>,
    pub(crate) capes: HashMap<String, Option<String>>,
    pub tasks: Vec<TaskInfo>,
    pub games: Vec<GameSessionInfo>,
    pub community: CommunityData,
    pub plans: HashMap<String, PlanRecord>,
    next_plan_id: u64,
}

impl Data {
    pub fn new() -> Self {
        Self {
            epoch: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| format!("epoch-{}", duration.as_nanos()))
                .unwrap_or_else(|_| "epoch-0".into()),
            log: std::collections::VecDeque::new(),
            revisions: ResourceRevisions::default(),
            state: BackendState::default(),
            names: Default::default(),
            capes: HashMap::new(),
            tasks: Vec::new(),
            games: Vec::new(),
            community: CommunityData {
                announcements: Vec::new(),
                recommendations: Vec::new(),
                quotes: Vec::new(),
            },
            plans: HashMap::new(),
            next_plan_id: 1,
        }
    }

    pub fn resource_snapshot<T: serde::Serialize>(
        &self,
        revision: u64,
        data: T,
    ) -> ResourceSnapshot {
        ResourceSnapshot {
            epoch: self.epoch.clone(),
            revision,
            data: serde_json::to_value(data).unwrap_or(serde_json::Value::Null),
        }
    }

    pub fn log(&mut self, message: &str) {
        if self.log.len() >= 500 {
            self.log.pop_front();
        }
        let now = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .unwrap_or_default();
        self.log.push_back(format!("{now} {message}"));
    }

    pub fn read_log(&self) -> String {
        self.log
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn touch(&mut self, resource: StateResource) {
        let revision = match resource {
            StateResource::Overview => &mut self.revisions.overview,
            StateResource::Settings => &mut self.revisions.settings,
            StateResource::Accounts => &mut self.revisions.accounts,
            StateResource::Instances => &mut self.revisions.instances,
            StateResource::InstanceMods => &mut self.revisions.instance_mods,
            StateResource::Servers => &mut self.revisions.servers,
            StateResource::Bookmarks => &mut self.revisions.bookmarks,
            StateResource::Tasks => &mut self.revisions.tasks,
            StateResource::GameSessions => &mut self.revisions.game_sessions,
            StateResource::Community => &mut self.revisions.community,
        };
        *revision = revision.saturating_add(1);
        let current = *revision;
        self.log(&format!("{resource:?} revision={current}"));
    }

    pub(crate) fn apply_names(&self, items: &mut [InstanceInfo]) {
        for item in items {
            if let Some(name) = self.names.get(&item.id) {
                item.display_name.clone_from(name);
            }
        }
    }

    pub(crate) fn replace_instance_catalog(&mut self, mut catalog: InstanceCatalogInfo) {
        self.apply_names(&mut catalog.items);
        self.state.instances = catalog.items;
        self.state.version_groups = catalog.version_groups;
        self.state.mods.clear();
        let selected = self
            .state
            .config
            .selected_instance_id
            .as_ref()
            .filter(|id| {
                self.state
                    .instances
                    .iter()
                    .any(|instance| &instance.id == *id)
            });
        if self.state.selected_instance_id.as_ref() != selected {
            self.state.selected_instance_id = selected.cloned();
            self.touch(StateResource::Overview);
        }
        self.touch(StateResource::Instances);
        self.touch(StateResource::InstanceMods);
    }

    pub fn ensure_settings_revision(&self, expected: u64) -> Result<(), ApiError> {
        if self.revisions.settings == expected {
            Ok(())
        } else {
            Err(ApiError {
                code: "CONFLICT".into(),
                message: "设置已在其他位置发生变化，请刷新后重试。".into(),
                retryable: true,
                field_errors: HashMap::new(),
            })
        }
    }

    pub fn create_uninstall_plan(
        &mut self,
        instance_id: &str,
        fingerprint: [u8; 32],
        ttl: Duration,
    ) -> Result<UninstallPreviewInfo, ApiError> {
        let instance = self
            .state
            .instances
            .iter()
            .find(|item| item.id == instance_id)
            .cloned()
            .ok_or_else(|| ApiError {
                code: "NOT_FOUND".into(),
                message: "实例不存在。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            })?;
        self.plans
            .retain(|_, p| p.expires_at > OffsetDateTime::now_utc());
        let plan_id = format!("{}-uninstall-{}", self.epoch, self.next_plan_id);
        self.next_plan_id = self.next_plan_id.saturating_add(1);
        let expires_at = OffsetDateTime::now_utc() + ttl;
        self.plans.insert(
            plan_id.clone(),
            PlanRecord {
                kind: "uninstall".into(),
                target_id: instance_id.into(),
                target_revision: self.revisions.instances,
                fingerprint,
                expires_at,
            },
        );
        Ok(UninstallPreviewInfo {
            plan_id,
            target_id: instance_id.into(),
            target_revision: self.revisions.instances as i64,
            expires_at: expires_at.format(&Rfc3339).unwrap_or_default(),
            name: instance.display_name,
            notice: "执行前会再次检查目标实例及修订号。".into(),
            paths: vec![format!(
                "{}/versions/{}",
                self.state.config.root(),
                instance.name
            )],
            shared: false,
        })
    }

    pub fn validate_plan(
        &self,
        plan_id: &str,
        kind: &str,
        current_revision: u64,
    ) -> Result<&PlanRecord, ApiError> {
        let plan = self.plans.get(plan_id).ok_or_else(|| ApiError {
            code: "PLAN_EXPIRED".into(),
            message: "操作计划不存在或已经失效。".into(),
            retryable: false,
            field_errors: HashMap::new(),
        })?;
        if plan.expires_at <= OffsetDateTime::now_utc() {
            return Err(ApiError {
                code: "PLAN_EXPIRED".into(),
                message: "操作计划已经过期，请重新预览。".into(),
                retryable: false,
                field_errors: HashMap::new(),
            });
        }
        let target_exists = plan.kind != "uninstall"
            || self
                .state
                .instances
                .iter()
                .any(|instance| instance.id == plan.target_id);
        if plan.kind != kind || plan.target_revision != current_revision || !target_exists {
            return Err(ApiError {
                code: "CONFLICT".into(),
                message: "目标已发生变化，请重新预览。".into(),
                retryable: true,
                field_errors: HashMap::new(),
            });
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_log_is_bounded() {
        let mut data = Data::new();
        for i in 0..505 {
            data.log(&format!("entry-{i}"));
        }
        let log = data.read_log();
        assert_eq!(log.lines().count(), 500);
        assert!(log.lines().next().unwrap().ends_with("entry-5"));
        assert!(log.ends_with("entry-504"));
    }

    #[test]
    fn state_revision_changes_only_after_mutation() {
        let mut data = Data::new();
        let first = data.revisions.settings;
        data.touch(StateResource::Settings);
        assert_eq!(data.revisions.settings, first + 1);
        assert_eq!(data.revisions.overview, 1);
        assert_eq!(data.revisions.tasks, 1);
        assert_eq!(
            data.ensure_settings_revision(first).unwrap_err().code,
            "CONFLICT"
        );

        data.touch(StateResource::Tasks);
        assert_eq!(data.revisions.tasks, 2);
        assert_eq!(data.revisions.settings, first + 1);
    }

    #[test]
    fn operation_plans_expire_and_detect_target_changes() {
        let mut data = Data::new();
        data.state.instances.push(InstanceInfo {
            id: "test".into(),
            name: "test".into(),
            display_name: "test".into(),
            loader: String::new(),
            mods: 0,
            updates: 0,
            minecraft: "1.21".into(),
            is_placeholder: false,
        });
        let valid = data
            .create_uninstall_plan("test", [0; 32], Duration::minutes(10))
            .unwrap();
        assert_eq!(
            data.validate_plan(&valid.plan_id, "uninstall", data.revisions.instances)
                .unwrap()
                .target_id,
            valid.target_id
        );

        data.revisions.instances = data.revisions.instances.saturating_add(1);
        assert_eq!(
            data.validate_plan(&valid.plan_id, "uninstall", data.revisions.instances)
                .unwrap_err()
                .code,
            "CONFLICT"
        );

        let expired = data
            .create_uninstall_plan("test", [0; 32], Duration::seconds(-1))
            .unwrap();
        assert_eq!(
            data.validate_plan(&expired.plan_id, "uninstall", data.revisions.instances)
                .unwrap_err()
                .code,
            "PLAN_EXPIRED"
        );
    }
}
