//! Portable HTTP listener configuration for the future Pumpkin plugin.
//!
//! No socket is opened here. The Pumpkin integration will use this validated
//! configuration when creating its HTTP listener.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use anyhow::{Context, Result, ensure};

/// Default HTTP port, overridable without recompilation.
pub const DEFAULT_PORT: u16 = 8080;
/// Environment variable for the listening port.
pub const PORT_ENV: &str = "MINEDMAP_PORT";
/// Environment variable for the listening IP address.
pub const BIND_ENV: &str = "MINEDMAP_BIND";

/// Validated HTTP listener configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginWebConfig {
    /// Listening IP address (loopback by default).
    pub bind: IpAddr,
    /// Listening port (8080 by default).
    pub port: u16,
}

impl Default for PluginWebConfig {
    fn default() -> Self {
        Self { bind: IpAddr::V4(Ipv4Addr::LOCALHOST), port: DEFAULT_PORT }
    }
}

impl PluginWebConfig {
    /// Parse explicit overrides; absent values use defaults. Port 0 is rejected.
    pub fn from_values(bind: Option<&str>, port: Option<&str>) -> Result<Self> {
        let mut config = Self::default();
        if let Some(bind) = bind {
            config.bind = bind.trim().parse().context("MINEDMAP_BIND must be an IPv4 or IPv6 address")?;
        }
        if let Some(port) = port {
            config.port = port.trim().parse::<u16>().context("MINEDMAP_PORT must be an integer from 1 to 65535")?;
        }
        ensure!(config.port != 0, "MINEDMAP_PORT must not be zero");
        Ok(config)
    }

    /// Load overrides from the plugin's environment.
    pub fn from_env() -> Result<Self> {
        fn read(name: &str) -> Result<Option<String>> {
            match std::env::var(name) {
                Ok(value) => Ok(Some(value)),
                Err(std::env::VarError::NotPresent) => Ok(None),
                Err(err) => Err(err).with_context(|| format!("Invalid environment variable {name}")),
            }
        }
        let bind = read(BIND_ENV)?;
        let port = read(PORT_ENV)?;
        Self::from_values(bind.as_deref(), port.as_deref())
    }

    /// Socket address to pass to the future HTTP listener.
    pub fn socket_addr(&self) -> SocketAddr {
        SocketAddr::new(self.bind, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_port_is_8080() {
        let config = PluginWebConfig::from_values(None, None).unwrap();
        assert_eq!(config.socket_addr().to_string(), "127.0.0.1:8080");
    }
    #[test]
    fn port_8100_and_explicit_bind() {
        let config = PluginWebConfig::from_values(Some("0.0.0.0"), Some("8100")).unwrap();
        assert_eq!(config.socket_addr().to_string(), "0.0.0.0:8100");
        assert_eq!(PluginWebConfig::from_values(Some("::1"), Some("8100")).unwrap().socket_addr().to_string(), "[::1]:8100");
    }
    #[test]
    fn rejects_invalid_addresses_and_ports() {
        for port in ["0", "65536", "-1", "abc", ""] {
            assert!(PluginWebConfig::from_values(None, Some(port)).is_err(), "{port}");
        }
        assert!(PluginWebConfig::from_values(Some("not-an-ip"), None).is_err());
    }
}
