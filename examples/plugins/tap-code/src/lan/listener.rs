//! Shared draft for the stopped and running Core. This never writes configuration.
use super::*;

#[derive(Clone)]
pub(crate) struct Draft {
    pub target: SocketAddrV4,
    custom: bool,
    error: Option<(&'static str, &'static str)>,
}

pub(crate) fn available(ip: Ipv4Addr, adapters: &[(Ipv4Addr, String)]) -> bool {
    matches!(ip, Ipv4Addr::LOCALHOST | Ipv4Addr::UNSPECIFIED)
        || adapters.iter().any(|(v, _)| *v == ip)
}

impl Draft {
    pub fn new(target: SocketAddrV4) -> Self {
        Self {
            target,
            custom: false,
            error: None,
        }
    }

    pub fn valid(&self) -> bool {
        self.error.is_none()
    }

    pub fn editing(&self, current: SocketAddrV4) -> bool {
        self.custom || !self.valid() || self.target != current
    }

    pub fn select(&mut self, value: &str, adapters: &[(Ipv4Addr, String)]) -> Result<()> {
        if value == "custom" {
            self.custom = true;
            self.error = Some(("请填写并提交 IPv4:端口。", "Enter and submit IPv4:port."));
        } else {
            let ip = value.parse()?;
            ensure!(
                available(ip, adapters),
                "网卡已变化，请刷新 / Refresh adapters"
            );
            self.target.set_ip(ip);
            self.custom = false;
            self.error = None;
        }
        Ok(())
    }

    pub fn edit(
        &mut self,
        id: &str,
        value: &str,
        adapters: &[(Ipv4Addr, String)],
        reset: SocketAddrV4,
    ) -> Result<()> {
        let value = value.trim();
        match id {
            "start.cancel" | "lan.cancel" => *self = Self::new(reset),
            "start.port" | "lan.port" if !self.custom => {
                let port = value
                    .parse::<u16>()
                    .ok()
                    .filter(|&p| p > 0 && value.bytes().all(|b| b.is_ascii_digit()));
                if let Some(port) = port {
                    self.target.set_port(port);
                    self.error = None;
                } else {
                    self.error = Some(("端口须为 1–65535。", "Enter a port between 1 and 65535."));
                }
            }
            "start.custom" | "lan.custom" if self.custom => match value.parse::<SocketAddrV4>() {
                Ok(addr) if addr.ip().is_unspecified() => {
                    self.error = Some((
                        "如需监听 0.0.0.0，请明确选择「所有网卡」。",
                        "Select All adapters to listen on 0.0.0.0.",
                    ));
                }
                Ok(addr) if addr.port() != 0 => {
                    if available(*addr.ip(), adapters) {
                        self.target = addr;
                        self.error = None;
                    } else {
                        self.error = Some((
                            "请选择本机可用的私网或受信任隧道地址。",
                            "Use an available local private or trusted tunnel address.",
                        ));
                    }
                }
                _ => {
                    self.error = Some((
                        "请输入 IPv4:端口，端口范围 1–65535。",
                        "Enter IPv4:port with a port between 1 and 65535.",
                    ))
                }
            },
            _ => bail!("请刷新再试 / Refresh and try again"),
        }
        Ok(())
    }

    pub fn controls(
        &self,
        mut card: View,
        saved: SocketAddrV4,
        adapters: &[(Ipv4Addr, String)],
        stopped: bool,
        english: bool,
    ) -> View {
        let t = |zh: &'static str, en: &'static str| if english { en } else { zh };
        let prefix = if stopped { "start" } else { "lan" };
        let mut options = vec![
            (
                "127.0.0.1".into(),
                t("仅本机 · 127.0.0.1", "Local only · 127.0.0.1").into(),
            ),
            (
                "0.0.0.0".into(),
                t("所有网卡 · 0.0.0.0", "All adapters · 0.0.0.0").into(),
            ),
        ];
        options.extend(
            adapters
                .iter()
                .take(21)
                .map(|(ip, name)| (ip.to_string(), format!("{name} · {ip}"))),
        );
        if !self.custom
            && let Some((ip, name)) = adapters
                .iter()
                .skip(21)
                .find(|(ip, _)| ip == self.target.ip())
        {
            options.pop();
            options.push((ip.to_string(), format!("{name} · {ip}")));
        }
        options.push(("custom".into(), t("自定义地址", "Custom address").into()));
        let selected = if self.custom {
            "custom".into()
        } else {
            self.target.ip().to_string()
        };
        card = card.choice(
            &format!("{prefix}.adapter"),
            t("监听范围", "Listen on"),
            &selected,
            options,
        );
        card = if self.custom {
            card.input(
                &format!("{prefix}.custom"),
                t("自定义地址", "Custom address"),
                "IPv4:PORT",
            )
        } else {
            card.input(
                &format!("{prefix}.port"),
                t("监听端口", "Port"),
                &self.target.port().to_string(),
            )
        };
        if self.editing(saved) {
            card = card.action(format!("{prefix}.cancel"), t("取消更改", "Cancel changes"));
        }
        if let Some((zh, en)) = self.error {
            card.0.body.push_str(&format!("\n{}", t(zh, en)));
            return card;
        }
        if self.target != saved {
            let label = t("待应用", "Pending");
            if card.2.rows.is_empty() {
                card.0
                    .body
                    .push_str(&format!("\n{label} · {} · ", self.target));
            } else {
                card.info(label, self.target.to_string(), false);
                card.0.body.push('\n');
            }
            card.0.body.push_str(if self.target.ip().is_loopback() {
                t(
                    "仅本机访问，保留设备授权。",
                    "Local only. Authorizations retained.",
                )
            } else if self.target.ip().is_unspecified() {
                t(
                    "所有网卡（含公网和新增网卡）均可访问，HTTP 明文传输。",
                    "All interfaces, including public and future ones, expose unencrypted HTTP.",
                )
            } else {
                t(
                    "HTTP 明文传输，仅限可信网络。",
                    "Unencrypted HTTP. Trusted networks only.",
                )
            });
        }
        card
    }
}
