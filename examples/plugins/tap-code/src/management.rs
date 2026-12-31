#![cfg(windows)]
use crate::lan::listener::{Draft, available};
use crate::{App, Client, View, lan, local};
use anyhow::{Context, Result, ensure};
use std::net::{Ipv4Addr, SocketAddrV4};

/// A preview, never a write. Pin the disk address as well as the chosen target.
pub(super) struct Start {
    pub saved: SocketAddrV4,
    draft: Draft,
    adapters: Vec<(Ipv4Addr, String)>,
    unavailable: Option<Ipv4Addr>,
}

impl Start {
    fn preview(
        saved: SocketAddrV4,
        prior: Option<Self>,
        adapters: Vec<(Ipv4Addr, String)>,
    ) -> Self {
        let mut draft = prior
            .filter(|p| p.saved == saved)
            .map_or_else(|| Draft::new(saved), |p| p.draft);
        let ip = *draft.target.ip();
        let adapters = lan::ordered_adapters(adapters, Some(ip), &serde_json::Value::Null);
        let unavailable = [ip, *saved.ip()]
            .into_iter()
            .find(|a| !available(*a, &adapters));
        if !available(ip, &adapters) {
            draft = Draft::new(SocketAddrV4::new(Ipv4Addr::LOCALHOST, saved.port()));
        }
        Self {
            saved,
            draft,
            adapters,
            unavailable,
        }
    }

    pub(super) fn select(&mut self, value: &str) -> Result<()> {
        self.draft.select(value, &self.adapters)
    }

    pub(super) fn edit(&mut self, id: &str, value: &str) -> Result<()> {
        let reset = if available(*self.saved.ip(), &self.adapters) {
            self.saved
        } else {
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.saved.port())
        };
        self.draft.edit(id, value, &self.adapters, reset)
    }

    pub fn controls(&self, mut card: View, english: bool) -> View {
        let t = |zh: &'static str, en: &'static str| if english { en } else { zh };
        if let Some(ip) = self.unavailable {
            card.0.body.push_str(&format!(
                "\n{ip} {}",
                t(
                    "不可用，请选择其他网卡或仅本机。",
                    "is unavailable. Choose another adapter or local only."
                )
            ));
        }
        card = self
            .draft
            .controls(card, self.saved, &self.adapters, true, english)
            .action("start.refresh", t("刷新网卡", "Refresh adapters"));
        if self.draft.valid() {
            if self.saved != self.draft.target {
                card = card.confirm("start.save", t("保存监听设置", "Save listener"));
            } else {
                card = card.confirm("component.start", t("启动", "Start"));
            }
        }
        card
    }
}

impl App {
    pub fn management(&mut self, stopped: bool) {
        let prior = self.start.take();
        if !stopped {
            return;
        }
        let Ok(saved) = Client::load() else { return };
        if let Ok(addr) = local::offline() {
            if saved
                .as_ref()
                .is_some_and(|c| c.base != format!("http://127.0.0.1:{}", addr.port()))
            {
                return;
            }
            self.start = Some(Start::preview(addr, prior, lan::interfaces()));
        }
    }

    pub(super) fn save_listener_draft(&mut self) -> Result<(SocketAddrV4, SocketAddrV4)> {
        ensure!(
            !self.service_pending && !self.sync.busy(),
            "操作进行中 / Busy"
        );
        let plan = self
            .start
            .take()
            .context("请重新检查监听 / Check listener again")?;
        ensure!(
            plan.draft.valid()
                && plan.saved != plan.draft.target
                && local::offline()? == plan.saved
                && available(*plan.draft.target.ip(), &lan::interfaces()),
            "监听或网卡已变化，请刷新 / Listener or adapter changed. Refresh first."
        );
        Ok((plan.saved, plan.draft.target))
    }

    pub fn service_request(&mut self, action: &str) -> Result<crate::Reply> {
        ensure!(
            !self.service_pending && !self.sync.busy(),
            "操作进行中 / Busy"
        );
        if action != "component.restart" {
            self.updates.switch = None;
        }
        let mut ticket = match action {
            "component.start" => {
                let plan = self
                    .start
                    .take()
                    .context("请重新检查监听 / Check listener again")?;
                ensure!(
                    plan.draft.valid()
                        && plan.saved == plan.draft.target
                        && local::offline()? == plan.saved,
                    "监听已变化，请刷新 / Listener changed. Refresh first."
                );
                local::Ticket::start(plan.saved, plan.saved)
            }
            "component.restart" => local::Ticket::online(
                self.detected.take().context("请重新检测 / Check again")?,
                None,
            )?,
            "component.listen" => {
                ensure!(
                    self.devices.address().is_none(),
                    "请先完成或取消配对 / Finish or cancel pairing first"
                );
                let c = Client::load()?.context("请重新连接 / Reconnect to Core")?;
                self.network.ticket(&c)?
            }
            _ => anyhow::bail!("Unexpected operation"),
        };
        if action == "component.restart"
            && let Some(plan) = &self.updates.switch
        {
            ensure!(
                plan.ready(),
                "待切换版本已变化，请刷新 / Staged release changed"
            );
            ticket.switch = Some(plan.clone());
        }
        let request = serde_json::to_value(&ticket)?;
        self.listener_change = ticket.listener_change();
        self.service_pending = true;
        Ok(crate::Reply::Component(request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_tunnel_offers_local_and_wifi_without_automatic_exposure() {
        let old = "100.80.90.7:3210".parse().unwrap();
        let wlan = ("192.168.1.2".parse().unwrap(), "WLAN".to_owned());
        let mut start = Start::preview(old, None, vec![wlan.clone()]);
        assert_eq!(start.unavailable, Some(*old.ip()));
        assert_eq!(start.draft.target.to_string(), "127.0.0.1:3210");
        start.select("0.0.0.0").unwrap();
        assert!(start.select("100.80.90.7").is_err());
        start.select("192.168.1.2").unwrap();
        let start = Start::preview(old, Some(start), vec![wlan]);
        assert_eq!(start.draft.target.to_string(), "192.168.1.2:3210");
        let view = start.controls(View::new("Core", ""), true);
        assert!(
            view.0
                .actions
                .iter()
                .any(|a| a.id == "start.save" && a.confirm)
        );
        assert!(view.0.actions.iter().any(|a| a.id == "start.refresh"));
        assert!(view.0.body.contains("100.80.90.7"));
        let start = Start::preview(old, Some(start), vec![]);
        assert_eq!(start.draft.target.to_string(), "127.0.0.1:3210");
        assert_eq!(start.unavailable.unwrap().to_string(), "192.168.1.2");
    }

    #[test]
    fn port_and_custom_entry_gate_start_and_save_until_valid() -> Result<()> {
        let saved = "127.0.0.1:3001".parse()?;
        let mut plan = Start::preview(
            saved,
            None,
            (1..40)
                .map(|n| (Ipv4Addr::new(10, 0, 0, n), "LAN".into()))
                .collect(),
        );
        let actions = |p: &Start| {
            p.controls(View::new("", ""), false)
                .0
                .actions
                .into_iter()
                .filter(|a| a.confirm)
                .map(|a| a.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(actions(&plan), ["component.start"]);
        for input in ["", "0", "-1", "65536", "http://127.0.0.1"] {
            plan.edit("start.port", input)?;
            assert!(actions(&plan).is_empty());
        }
        plan.edit("start.port", "65535")?;
        assert_eq!(actions(&plan), ["start.save"]);
        plan.select("custom")?;
        assert!(actions(&plan).is_empty());
        for input in [
            "localhost:8080",
            "10.0.0.1:0",
            "10.0.0.1:65536",
            "10.0.0.42:123",
            "0.0.0.0:123",
            "https://10.0.0.1:123",
        ] {
            plan.edit("start.custom", input)?;
            assert!(actions(&plan).is_empty());
        }
        plan.edit("start.custom", "10.0.0.39:4500")?;
        assert_eq!(plan.draft.target.to_string(), "10.0.0.39:4500");
        assert_eq!(actions(&plan), ["start.save"]);
        plan.edit("start.cancel", "")?;
        assert_eq!(plan.draft.target, saved);
        assert_eq!(actions(&plan), ["component.start"]);
        Ok(())
    }

    #[test]
    fn unchanged_adapter_keeps_start_and_is_not_truncated() {
        let saved = "100.80.90.7:3001".parse::<SocketAddrV4>().unwrap();
        let mut adapters: Vec<_> = (1..40)
            .map(|n| (Ipv4Addr::new(10, 0, 0, n), format!("LAN {n}")))
            .collect();
        adapters.push((*saved.ip(), "VPN".into()));
        let start = Start::preview(saved, None, adapters);
        assert!(start.draft.valid());
        assert_eq!(start.draft.target, saved);
        let view = start.controls(View::new("Core", ""), false);
        let crate::sdk::Control::Choice {
            options, selected, ..
        } = &view.1.controls[0]
        else {
            panic!()
        };
        assert_eq!(options.len(), 24);
        assert_eq!(selected, "100.80.90.7");
        assert!(options.iter().any(|o| &o.value == selected));
    }
}
