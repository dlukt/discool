mod settings;

pub use settings::{
    AttachmentConfig, AuthConfig, AvatarConfig, BackupConfig, Config, DatabaseConfig, EmailConfig,
    LogConfig, LogFormat, MetricsConfig, P2pConfig, ServerConfig, VoiceConfig, VoiceTurnConfig,
};

pub fn load() -> Result<Config, config::ConfigError> {
    use config::{Config as ConfigBuilder, File, FileFormat};

    let mut builder = ConfigBuilder::builder()
        .add_source(File::new("/etc/discool/config.toml", FileFormat::Toml).required(false))
        .add_source(File::new("config.toml", FileFormat::Toml).required(false));

    if let Ok(path) = std::env::var("DISCOOL_CONFIG") {
        builder = builder.add_source(File::new(&path, FileFormat::Toml).required(true));
    }

    builder
        .add_source(environment())
        .build()?
        .try_deserialize::<Config>()
}

// Do not turn on `try_parsing` to get list support: it also rewrites plain strings that look like
// numbers, such as a password of `007`. List settings split their own value instead.
fn environment() -> config::Environment {
    config::Environment::with_prefix("DISCOOL")
        .prefix_separator("_")
        .separator("__")
}

#[cfg(test)]
mod tests {
    use super::*;
    use config::{Config as ConfigBuilder, ConfigError, File, FileFormat};

    fn load_from(toml: &str, env: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let env = env
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        ConfigBuilder::builder()
            .add_source(File::from_str(toml, FileFormat::Toml))
            .add_source(environment().source(Some(env)))
            .build()?
            .try_deserialize()
    }

    #[test]
    fn env_sets_list_with_single_value() {
        let cfg = load_from(
            "",
            &[("DISCOOL_VOICE__STUN_URLS", "stun:stun.example.com:3478")],
        )
        .unwrap();

        assert_eq!(cfg.voice.stun_urls, ["stun:stun.example.com:3478"]);
    }

    #[test]
    fn env_splits_lists_at_commas() {
        let cfg = load_from(
            "",
            &[
                (
                    "DISCOOL_VOICE__STUN_URLS",
                    "stun:a.example.com:3478, stuns:b.example.com:5349,",
                ),
                (
                    "DISCOOL_P2P__BOOTSTRAP_PEERS",
                    "/ip4/203.0.113.10/tcp/4001,/ip4/203.0.113.11/tcp/4001",
                ),
            ],
        )
        .unwrap();

        assert_eq!(
            cfg.voice.stun_urls,
            ["stun:a.example.com:3478", "stuns:b.example.com:5349"]
        );
        assert_eq!(
            cfg.p2p.bootstrap_peers,
            ["/ip4/203.0.113.10/tcp/4001", "/ip4/203.0.113.11/tcp/4001"]
        );
    }

    #[test]
    fn env_list_replaces_list_from_file() {
        let toml = r#"
            [voice]
            stun_urls = ["stun:a.example.com:3478", "stun:b.example.com:3478"]
            [p2p]
            bootstrap_peers = ["/ip4/203.0.113.10/tcp/4001"]
        "#;

        let cfg = load_from(toml, &[]).unwrap();
        assert_eq!(
            cfg.voice.stun_urls,
            ["stun:a.example.com:3478", "stun:b.example.com:3478"]
        );
        assert_eq!(cfg.p2p.bootstrap_peers, ["/ip4/203.0.113.10/tcp/4001"]);

        let cfg = load_from(
            toml,
            &[
                ("DISCOOL_VOICE__STUN_URLS", "stun:c.example.com:3478"),
                ("DISCOOL_P2P__BOOTSTRAP_PEERS", ""),
            ],
        )
        .unwrap();
        assert_eq!(cfg.voice.stun_urls, ["stun:c.example.com:3478"]);
        assert!(cfg.p2p.bootstrap_peers.is_empty());
    }

    #[test]
    fn env_list_index_error_names_the_supported_format() {
        let err = load_from(
            "",
            &[("DISCOOL_VOICE__STUN_URLS__0", "stun:stun.example.com:3478")],
        )
        .unwrap_err()
        .to_string();

        assert!(err.contains("voice.stun_urls"), "{err}");
        assert!(err.contains("comma-separated"), "{err}");
    }

    #[test]
    fn env_keeps_strings_as_written() {
        let cfg = load_from(
            "",
            &[
                ("DISCOOL_EMAIL__SMTP_PASSWORD", "007"),
                ("DISCOOL_EMAIL__SERVER_SECRET", "1e5,TRUE"),
            ],
        )
        .unwrap();

        assert_eq!(cfg.email.smtp_password.as_deref(), Some("007"));
        assert_eq!(cfg.email.server_secret, "1e5,TRUE");
    }
}
