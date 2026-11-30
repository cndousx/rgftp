use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// 生成一个足够唯一且可排序的 id，同时不引入 UUID 依赖。
pub fn new_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let counter = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{nanos:x}-{counter:x}")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum AuthMethod {
    Password { password: String },
    PrivateKey { path: String, passphrase: String },
}

impl Default for AuthMethod {
    fn default() -> Self {
        Self::Password {
            password: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionGroup {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub group_id: Option<String>,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: AuthMethod,
    /// 为空表示使用服务器报告的登录/主目录。
    #[serde(default)]
    pub remote_dir: String,
}

impl ConnectionProfile {
    pub fn endpoint(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ThemePreference {
    Light,
    Dark,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub groups: Vec<ConnectionGroup>,
    #[serde(default)]
    pub connections: Vec<ConnectionProfile>,
    #[serde(default)]
    pub local_dir: Option<PathBuf>,
    /// `None` 表示尚未保存手动选择，因此使用系统主题。
    #[serde(default)]
    pub theme: Option<ThemePreference>,
}

impl Settings {
    pub fn load() -> Self {
        let path = config_path();
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(mut settings) = serde_json::from_str::<Settings>(&text)
        {
            if settings.normalize_groups() {
                settings.save();
            }
            return settings;
        }

        Self {
            groups: vec![ConnectionGroup {
                id: new_id("group"),
                name: "我的连接".to_string(),
            }],
            connections: Vec::new(),
            local_dir: None,
            theme: None,
        }
    }

    /// 每个连接都必须属于一个已存在的分组，因此把游离连接归入第一个分组（必要时创建一个）。
    /// 返回是否有内容被更改。
    fn normalize_groups(&mut self) -> bool {
        let mut changed = false;
        if self.groups.is_empty() && !self.connections.is_empty() {
            self.groups.push(ConnectionGroup {
                id: new_id("group"),
                name: "我的连接".to_string(),
            });
            changed = true;
        }
        let Some(fallback) = self.groups.first().map(|group| group.id.clone()) else {
            return changed;
        };
        let group_ids: Vec<String> = self.groups.iter().map(|group| group.id.clone()).collect();
        for connection in &mut self.connections {
            let valid = connection
                .group_id
                .as_ref()
                .is_some_and(|id| group_ids.iter().any(|group_id| group_id == id));
            if !valid {
                connection.group_id = Some(fallback.clone());
                changed = true;
            }
        }
        changed
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }

    pub fn connection(&self, id: &str) -> Option<&ConnectionProfile> {
        self.connections.iter().find(|c| c.id == id)
    }

    pub fn group(&self, id: &str) -> Option<&ConnectionGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// 选择真正会改变顺序的目标侧。
    /// 当指针位于条目当前所在的一侧时，改用另一侧，这样把条目拖到相邻项上仍然能重排列表。
    pub fn normalize_group_drop(&self, id: &str, target_id: &str, after: bool) -> bool {
        let Some(from) = self.groups.iter().position(|group| group.id == id) else {
            return after;
        };
        let Some(target) = self.groups.iter().position(|group| group.id == target_id) else {
            return after;
        };
        let no_op = if after {
            from == target + 1
        } else {
            from + 1 == target
        };
        if no_op { !after } else { after }
    }

    /// 与 [`Self::normalize_group_drop`] 相同，但比较的是连接在其所属分组内的位置，也就是侧边栏显示的顺序。
    pub fn normalize_connection_drop(&self, id: &str, target_id: &str, after: bool) -> bool {
        let Some(source) = self.connection(id) else {
            return after;
        };
        let Some(target) = self.connection(target_id) else {
            return after;
        };
        if source.group_id != target.group_id {
            return after;
        }

        let mut from = None;
        let mut to = None;
        let mut index = 0;
        for connection in &self.connections {
            if connection.group_id == source.group_id {
                if connection.id == id {
                    from = Some(index);
                }
                if connection.id == target_id {
                    to = Some(index);
                }
                index += 1;
            }
        }
        let (Some(from), Some(to)) = (from, to) else {
            return after;
        };
        let no_op = if after {
            from == to + 1
        } else {
            from + 1 == to
        };
        if no_op { !after } else { after }
    }

    /// 将已保存的分组移动到另一个分组旁边。返回是否找到目标。
    pub fn move_group(&mut self, id: &str, target_id: &str, after: bool) -> bool {
        if id == target_id {
            return false;
        }
        let after = self.normalize_group_drop(id, target_id, after);
        let Some(from) = self.groups.iter().position(|group| group.id == id) else {
            return false;
        };
        if !self.groups.iter().any(|group| group.id == target_id) {
            return false;
        }

        let group = self.groups.remove(from);
        let to = self
            .groups
            .iter()
            .position(|group| group.id == target_id)
            .expect("target group checked above");
        let to = if after { to + 1 } else { to };
        self.groups.insert(to, group);
        true
    }

    /// 将连接移动到另一个连接旁边，并采用目标连接所属的分组。
    pub fn move_connection(&mut self, id: &str, target_id: &str, after: bool) -> bool {
        if id == target_id {
            return false;
        }
        let after = self.normalize_connection_drop(id, target_id, after);
        let Some(from) = self
            .connections
            .iter()
            .position(|connection| connection.id == id)
        else {
            return false;
        };
        let Some(target_group) = self
            .connections
            .iter()
            .find(|connection| connection.id == target_id)
            .map(|connection| connection.group_id.clone())
        else {
            return false;
        };

        let mut connection = self.connections.remove(from);
        connection.group_id = target_group;
        let to = self
            .connections
            .iter()
            .position(|connection| connection.id == target_id)
            .expect("target connection checked above");
        let to = if after { to + 1 } else { to };
        self.connections.insert(to, connection);
        true
    }

    /// 将连接移动到现有分组的末尾。
    pub fn move_connection_to_group(&mut self, id: &str, group_id: &str) -> bool {
        if !self.groups.iter().any(|group| group.id == group_id) {
            return false;
        }
        let Some(from) = self
            .connections
            .iter()
            .position(|connection| connection.id == id)
        else {
            return false;
        };

        let mut connection = self.connections.remove(from);
        connection.group_id = Some(group_id.to_string());
        self.connections.push(connection);
        true
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("profiles.json")
}

fn config_dir() -> PathBuf {
    dirs::config_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("rgftp")
}

/// 用户明确信任的服务器主机密钥。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KnownHost {
    pub host: String,
    pub port: u16,
    /// 算法名称，例如 `ssh-ed25519`。
    #[serde(default)]
    pub key_type: String,
    /// OpenSSH 编码的公钥，例如 `ssh-ed25519 AAAA...`。
    pub public_key: String,
    /// 人类可读的指纹，例如 `SHA256:...`。
    #[serde(default)]
    pub fingerprint: String,
}

/// 此应用信任的主机密钥。
///
/// 刻意与 `~/.ssh/known_hosts` 分开：RGFTP 保留自己的列表，因此绝不会悄悄改写 OpenSSH 管理的文件。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct KnownHosts {
    #[serde(default)]
    pub hosts: Vec<KnownHost>,
}

impl KnownHosts {
    pub fn load() -> Self {
        let path = known_hosts_path();
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = known_hosts_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }

    /// 查找为某个主机、端口和密钥算法记录的密钥。
    ///
    /// 密钥按算法分别记录，因为服务器可能会合法地提供多个主机密钥（例如 Ed25519 和 RSA）。
    pub fn find(&self, host: &str, port: u16, key_type: &str) -> Option<&KnownHost> {
        self.hosts.iter().find(|entry| {
            entry.port == port
                && entry.key_type.eq_ignore_ascii_case(key_type)
                && entry.host.eq_ignore_ascii_case(host.trim())
        })
    }

    /// 添加或替换某个主机和算法的已存密钥，这样密钥变更后不会留下陈旧条目。
    pub fn upsert(&mut self, entry: KnownHost) {
        let host = entry.host.trim().to_string();
        self.hosts.retain(|existing| {
            !(existing.port == entry.port
                && existing
                    .key_type
                    .eq_ignore_ascii_case(entry.key_type.as_str())
                && existing.host.eq_ignore_ascii_case(&host))
        });
        self.hosts.push(KnownHost { host, ..entry });
    }
}

pub fn known_hosts_path() -> PathBuf {
    config_dir().join("known_hosts.json")
}

/// 任一文件面板中的一行。
#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Unix 时间戳（秒）。
    pub modified: Option<i64>,
    /// 文件系统提供时的 Unix 权限位。
    pub permissions: Option<u32>,
    /// 隐藏文件（点文件，或 Windows 隐藏/系统属性）保留在`all_entries` 中，但从可见列表中过滤掉。
    pub hidden: bool,
}

pub fn sort_entries(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_preference_round_trips_and_defaults_to_system() {
        let settings = Settings {
            theme: Some(ThemePreference::Dark),
            ..Default::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"theme\":\"Dark\""));

        let parsed: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.theme, Some(ThemePreference::Dark));

        let legacy: Settings = serde_json::from_str(r#"{"groups":[],"connections":[]}"#).unwrap();
        assert_eq!(legacy.theme, None);
    }

    fn group(id: &str) -> ConnectionGroup {
        ConnectionGroup {
            id: id.to_string(),
            name: id.to_string(),
        }
    }

    fn connection(id: &str, group_id: Option<&str>) -> ConnectionProfile {
        ConnectionProfile {
            id: id.to_string(),
            name: id.to_string(),
            group_id: group_id.map(str::to_string),
            host: "example.test".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::default(),
            remote_dir: String::new(),
        }
    }

    fn group_ids(settings: &Settings) -> Vec<&str> {
        settings
            .groups
            .iter()
            .map(|group| group.id.as_str())
            .collect()
    }

    fn connection_ids(settings: &Settings) -> Vec<&str> {
        settings
            .connections
            .iter()
            .map(|connection| connection.id.as_str())
            .collect()
    }

    #[test]
    fn groups_and_connections_can_be_reordered() {
        let mut settings = Settings {
            groups: vec![group("a"), group("b"), group("c")],
            connections: vec![
                connection("1", Some("a")),
                connection("2", Some("a")),
                connection("3", Some("b")),
            ],
            ..Default::default()
        };

        assert!(settings.move_group("c", "a", false));
        assert_eq!(group_ids(&settings), ["c", "a", "b"]);
        assert!(settings.move_group("c", "b", true));
        assert_eq!(group_ids(&settings), ["a", "b", "c"]);
        assert!(!settings.move_group("a", "a", true));
        // 拖放到已经占用的相邻侧时，仍然必须产生移动，而不是什么都不做。
        assert!(!settings.normalize_group_drop("b", "a", true));
        assert!(settings.move_group("c", "b", true));
        assert_eq!(group_ids(&settings), ["a", "c", "b"]);

        assert!(settings.move_connection("3", "1", true));
        assert_eq!(connection_ids(&settings), ["1", "3", "2"]);
        assert_eq!(
            settings.connection("3").unwrap().group_id.as_deref(),
            Some("a")
        );

        assert!(settings.move_connection("3", "2", false));
        assert_eq!(connection_ids(&settings), ["1", "2", "3"]);
        assert!(settings.move_connection("3", "2", true));
        assert_eq!(connection_ids(&settings), ["1", "3", "2"]);
    }

    #[test]
    fn dropping_the_second_item_onto_the_first_reorders() {
        let mut settings = Settings {
            groups: vec![group("a"), group("b")],
            connections: vec![connection("1", Some("a")), connection("2", Some("a"))],
            ..Default::default()
        };

        // 指针可能位于第一行/表头的下半部分，这通常意味着“在第一个条目之后”，从而成为空操作。
        assert!(settings.move_group("b", "a", true));
        assert_eq!(group_ids(&settings), ["b", "a"]);
        assert!(settings.move_connection("2", "1", true));
        assert_eq!(connection_ids(&settings), ["2", "1"]);
    }

    #[test]
    fn connections_can_move_to_another_group() {
        let mut settings = Settings {
            groups: vec![group("a"), group("b")],
            connections: vec![connection("1", Some("a")), connection("2", Some("b"))],
            ..Default::default()
        };

        assert!(settings.move_connection_to_group("1", "b"));
        assert_eq!(
            settings.connection("1").unwrap().group_id.as_deref(),
            Some("b")
        );
        assert_eq!(connection_ids(&settings), ["2", "1"]);

        assert!(!settings.move_connection_to_group("1", "missing"));
        assert!(!settings.move_connection_to_group("missing", "a"));
    }

    #[test]
    fn ungrouped_connections_are_adopted_by_the_first_group() {
        let mut settings = Settings {
            connections: vec![connection("1", None)],
            ..Default::default()
        };
        assert!(settings.normalize_groups());
        assert_eq!(settings.groups.len(), 1);
        assert_eq!(
            settings.connection("1").unwrap().group_id.as_deref(),
            Some(settings.groups[0].id.as_str())
        );

        let mut settings = Settings {
            groups: vec![group("a")],
            connections: vec![
                connection("1", None),
                connection("2", Some("missing")),
                connection("3", Some("a")),
            ],
            ..Default::default()
        };
        assert!(settings.normalize_groups());
        assert_eq!(
            settings.connection("1").unwrap().group_id.as_deref(),
            Some("a")
        );
        assert_eq!(
            settings.connection("2").unwrap().group_id.as_deref(),
            Some("a")
        );
        assert_eq!(
            settings.connection("3").unwrap().group_id.as_deref(),
            Some("a")
        );
    }

    #[test]
    fn known_hosts_replace_the_key_for_the_same_endpoint() {
        let mut known_hosts = KnownHosts::default();
        known_hosts.upsert(KnownHost {
            host: "Example.test".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
            public_key: "ssh-ed25519 old".to_string(),
            fingerprint: "SHA256:old".to_string(),
        });

        assert!(
            known_hosts
                .find("example.test", 22, "ssh-ed25519")
                .is_some()
        );
        assert!(
            known_hosts
                .find("example.test", 2222, "ssh-ed25519")
                .is_none()
        );
        assert!(known_hosts.find("example.test", 22, "ssh-rsa").is_none());

        known_hosts.upsert(KnownHost {
            host: "example.test".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
            public_key: "ssh-ed25519 new".to_string(),
            fingerprint: "SHA256:new".to_string(),
        });

        assert_eq!(known_hosts.hosts.len(), 1);
        assert_eq!(
            known_hosts
                .find("example.test", 22, "ssh-ed25519")
                .unwrap()
                .public_key,
            "ssh-ed25519 new"
        );

        // 不同的算法会单独存储，而不是替换 Ed25519 条目。
        known_hosts.upsert(KnownHost {
            host: "example.test".to_string(),
            port: 22,
            key_type: "ssh-rsa".to_string(),
            public_key: "ssh-rsa new".to_string(),
            fingerprint: "SHA256:rsa".to_string(),
        });
        assert_eq!(known_hosts.hosts.len(), 2);
        assert!(
            known_hosts
                .find("example.test", 22, "ssh-ed25519")
                .is_some()
        );
        assert!(known_hosts.find("example.test", 22, "ssh-rsa").is_some());
    }
}
