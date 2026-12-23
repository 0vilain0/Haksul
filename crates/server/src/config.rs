use std::{env, net::SocketAddr, path::Path};

pub struct ServerConfig {
    pub database_url: String,
    pub bind_addr: SocketAddr,
    pub session_secret: String,
}

impl ServerConfig {
    pub fn from_env() -> Self {
        if Path::new(".env").exists() {
            dotenvy::dotenv().expect("Unable to load .env");
        }

        let database_url = required("DATABASE_URL");
        let bind_addr = required("BIND_ADDR")
            .parse()
            .expect("BIND_ADDR must be a valid socket address");
        let session_secret = required("SESSION_SECRET");
        assert!(
            session_secret.len() >= 32,
            "SESSION_SECRET must contain at least 32 bytes"
        );

        Self {
            database_url,
            bind_addr,
            session_secret,
        }
    }
}

fn required(name: &str) -> String {
    let value = env::var(name)
        .unwrap_or_else(|_| panic!("{name} must be set"))
        .trim()
        .to_owned();
    assert!(!value.is_empty(), "{name} must not be empty");
    value
}
