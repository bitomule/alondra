// implements: disk-gate
//! Alondra's card for a machine that stops nodes: the disk nearly full, or a node that declared it
//! waits for the machine. One card per incident; its body holds the numbers so every client words
//! it in its own language. Memory never raises one: Alondra paces the nodes by itself.

use serde::{Deserialize, Serialize};

use crate::text::Lang;
use crate::text::{t, tf};

pub const MACHINE_PREFIX: &str = "machine-";
pub const MACHINE_FIXED_OPTION: &str = "fixed";
pub const MACHINE_FIXED_LABEL: &str = "I've fixed it";
const NAMES_SHOWN: usize = 3;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MachineCause {
    Disk,
    /// Only in records from before memory stopped raising cards; read to retire them.
    Memory,
    /// Memory keeps the gate from starting anything while no node of Alondra works.
    MemoryHeld,
    Load,
    /// A node said it waits for the machine and no gauge shows why.
    Declared,
}

/// What a node says it waits for. Nothing names the subscription's usage: a wait for it cannot be
/// declared.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MachineResource {
    Memory,
    Disk,
    Cpu,
    BuildQueue,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MachineCard {
    pub cause: MachineCause,
    pub disk_free: u64,
    /// The stopped nodes, by the title of their task.
    #[serde(default)]
    pub nodes: Vec<String>,
    /// What a node declared, when it is the only explanation.
    #[serde(default)]
    pub reason: Option<String>,
    /// The resource that node declared; none from a CLI older than the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<MachineResource>,
    /// Minutes the nodes have waited, on the reminder.
    #[serde(default)]
    pub minutes: Option<u64>,
    /// The user said they fixed it and the gauge still measures the problem.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// Space macOS could purge by itself but has not, when that is why the disk is low: then
    /// `disk_free` is the space free right now.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub purgeable: u64,
    /// What the system keeps wired, when memory holds the queue with no node working.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wired: u64,
    /// What swap holds, on that same card.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub swap: u64,
    /// The largest programs outside Alondra, on that same card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<(String, u64)>,
}

fn is_zero(bytes: &u64) -> bool {
    *bytes == 0
}

/// "0 B", "450 MB", "4.2 GB".
pub fn bytes_text(bytes: u64, lang: Lang) -> String {
    let text = if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{} MB", bytes / 1_000_000)
    } else {
        format!("{bytes} B")
    };
    match lang {
        Lang::En => text,
        Lang::Es => text.replace('.', ","),
    }
}

impl MachineCard {
    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    fn names(&self, lang: Lang) -> String {
        if self.nodes.len() > NAMES_SHOWN {
            return tf!(lang, "{count} nodes", "{count} nodos", count = self.nodes.len());
        }
        self.nodes.join(", ")
    }

    /// The stopped nodes the card does not name on its face, all of them.
    pub fn detail(&self, lang: Lang) -> Option<String> {
        (self.cause != MachineCause::MemoryHeld && self.nodes.len() > NAMES_SHOWN).then(|| {
            let list: String = self.nodes.iter().map(|name| format!("\n- {name}")).collect();
            format!("**{}**\n{list}", t!(lang, "Stopped nodes", "Nodos parados"))
        })
    }

    fn memory_held_text(&self, lang: Lang) -> (String, String) {
        let need = if self.still {
            t!(lang, "Still no room: free memory or restart the Mac", "Sigue sin sitio: libera memoria o reinicia el Mac")
        } else {
            t!(lang, "Free memory or restart the Mac: the queue cannot start", "Libera memoria o reinicia el Mac: la cola no puede arrancar")
        };
        let system = tf!(lang, "system {size}", "sistema {size}", size = bytes_text(self.wired, lang));
        let swap = tf!(lang, "swap {size}", "swap {size}", size = bytes_text(self.swap, lang));
        let holders: Vec<String> = [(self.wired > 0).then_some(system), (self.swap > 0).then_some(swap)].into_iter().flatten()
            .chain(self.others.iter().map(|(name, bytes)| format!("{name} {}", bytes_text(*bytes, lang)))).collect();
        let who = if holders.is_empty() { String::new() } else { tf!(lang, "Memory held by: {holders}. ", "Ocupan la memoria: {holders}. ", holders = holders.join(", ")) };
        let advice = t!(lang, "No node of Alondra is working, so waiting will not free it. Restart the Mac or close those programs; Alondra carries on by itself once there is room.",
            "Ningún nodo de Alondra trabaja, así que esperar no la libera. Reinicia el Mac o cierra esos programas; Alondra sigue sola en cuanto haya sitio.");
        (need.into(), format!("{who}{advice}").chars().take(240).collect())
    }

    /// The card's `need` and `why`.
    pub fn text(&self, lang: Lang) -> (String, String) {
        if self.cause == MachineCause::MemoryHeld {
            return self.memory_held_text(lang);
        }
        let free = bytes_text(self.disk_free, lang);
        let purgeable = bytes_text(self.purgeable, lang);
        let unpurged = self.purgeable > 0;
        let need = match self.cause {
            MachineCause::Disk if unpurged && self.still => tf!(lang, "Still: {free} free right now", "Sigue: {free} libres ahora mismo"),
            MachineCause::Disk if unpurged && self.nodes.is_empty() => tf!(lang, "Free up disk space: only {free} free right now", "Libera espacio en disco: solo {free} libres ahora mismo"),
            MachineCause::Disk if unpurged => tf!(lang, "Free up disk space: {free} free right now", "Libera espacio en disco: {free} libres ahora mismo"),
            MachineCause::Disk if self.still => tf!(lang, "Still: {free} free left", "Sigue: quedan {free} libres"),
            MachineCause::Disk if self.nodes.is_empty() => tf!(lang, "Free up disk space: only {free} left", "Libera espacio en disco: solo quedan {free}"),
            MachineCause::Disk => tf!(lang, "Free up disk space: {free} left", "Libera espacio en disco: quedan {free}"),
            MachineCause::Memory | MachineCause::MemoryHeld => t!(lang, "Memory was at its limit", "La memoria estuvo al límite").into(),
            MachineCause::Load => t!(lang, "Lighten the Mac's load: the CPU is at its limit", "Alivia la carga del Mac: la CPU está al límite").into(),
            MachineCause::Declared => t!(lang, "Check the Mac: nodes are waiting for the machine", "Revisa el Mac: hay nodos esperando a la máquina").into(),
        };
        let stopped = match (self.nodes.len(), self.minutes) {
            (0, _) => t!(lang, "No node has stopped yet; past this point they fail.", "Aún no se ha parado ningún nodo; a partir de aquí empiezan a fallar.").into(),
            (_, Some(minutes)) => tf!(lang, "Still stopped after {minutes} min: {names}.", "Siguen parados tras {minutes} min: {names}.", names = self.names(lang)),
            _ => tf!(lang, "Stopped: {names}.", "Parados: {names}.", names = self.names(lang)),
        };
        let cause = match self.cause {
            MachineCause::Disk if unpurged => tf!(lang, "Only {free} free: macOS has not yet freed {purgeable} of snapshots and caches. Alondra starts no new node until there is space.",
                "Solo {free} libres: macOS aún no ha liberado {purgeable} de instantáneas y cachés. Alondra no lanzará nodos nuevos hasta que haya espacio."),
            MachineCause::Disk => tf!(lang, "Disk nearly full ({free} free). Alondra starts no new node until there is space.",
                "Disco casi lleno ({free} libres). Alondra no lanzará nodos nuevos hasta que haya espacio."),
            MachineCause::Memory | MachineCause::MemoryHeld => String::new(),
            MachineCause::Load => t!(lang, "CPU at its limit.", "CPU al límite.").into(),
            MachineCause::Declared => match &self.reason {
                Some(reason) => tf!(lang, "A node says: {reason}.", "Un nodo dice: {reason}.", reason = reason.trim_end_matches('.')),
                None => String::new(),
            },
        };
        let action = t!(lang, "They carry on by themselves once it recovers.", "Continúan solos cuando se recupere.");
        let why = [cause, stopped, action.into()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
        (need, why.chars().take(240).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(cause: MachineCause, nodes: &[&str]) -> MachineCard {
        MachineCard { cause, disk_free: 0, nodes: nodes.iter().map(|n| n.to_string()).collect(), reason: None, resource: None, minutes: None, still: false, purgeable: 0, wired: 0, swap: 0, others: vec![] }
    }

    #[test]
    fn a_full_disk_names_the_free_space_and_the_stopped_nodes_in_both_languages() {
        let full = card(MachineCause::Disk, &["Fase 0: quitar versión de identificadores", "Lumo"]);
        assert_eq!(MachineCard::from_body(&full.to_body()), Some(full.clone()));
        let (need, why) = full.text(Lang::Es);
        assert_eq!(need, "Libera espacio en disco: quedan 0 B");
        assert_eq!(why, "Disco casi lleno (0 B libres). Alondra no lanzará nodos nuevos hasta que haya espacio. Parados: Fase 0: quitar versión de identificadores, Lumo. Continúan solos cuando se recupere.");
        assert_eq!(full.text(Lang::En).0, "Free up disk space: 0 B left");
    }

    #[test]
    fn a_warning_before_any_node_stops_and_a_reminder_say_so() {
        let warning = MachineCard { disk_free: 4_200_000_000, ..card(MachineCause::Disk, &[]) };
        assert_eq!(warning.text(Lang::Es).0, "Libera espacio en disco: solo quedan 4,2 GB");
        assert!(warning.text(Lang::En).1.contains("No node has stopped yet"));
        let reminder = MachineCard { minutes: Some(30), ..card(MachineCause::Disk, &["a", "b", "c", "d", "e"]) };
        assert_eq!(reminder.text(Lang::En), ("Free up disk space: 0 B left".into(),
            "Disk nearly full (0 B free). Alondra starts no new node until there is space. Still stopped after 30 min: 5 nodes. They carry on by themselves once it recovers.".into()));
    }

    // spec: card-reading/whole-lists/the-opened-card-lists-every-name [unit]
    #[test]
    fn the_opened_card_names_every_stopped_node() {
        let names = ["n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8"];
        let detail = card(MachineCause::Disk, &names).detail(Lang::Es).expect("the face counts them");
        assert!(names.iter().all(|name| detail.matches(name).count() == 1), "{detail}");
    }

    #[test]
    fn a_card_that_named_another_volume_still_reads_as_the_macs_disk() {
        let old = MachineCard::from_body(r#"{"cause":"disk","disk_free":0,"disk":"Externo"}"#).unwrap();
        assert_eq!(old.purgeable, 0);
        assert_eq!(old.text(Lang::En).0, "Free up disk space: only 0 B left");
    }

    #[test]
    fn a_disk_low_because_macos_has_not_purged_says_what_it_could_free() {
        let unpurged = MachineCard { disk_free: 1_200_000_000, purgeable: 14_300_000_000, ..card(MachineCause::Disk, &[]) };
        assert_eq!(MachineCard::from_body(&unpurged.to_body()), Some(unpurged.clone()));
        assert_eq!(unpurged.text(Lang::En), ("Free up disk space: only 1.2 GB free right now".into(),
            "Only 1.2 GB free: macOS has not yet freed 14.3 GB of snapshots and caches. Alondra starts no new node until there is space. No node has stopped yet; past this point they fail. They carry on by themselves once it recovers.".into()));
        assert_eq!(unpurged.text(Lang::Es), ("Libera espacio en disco: solo 1,2 GB libres ahora mismo".into(),
            "Solo 1,2 GB libres: macOS aún no ha liberado 14,3 GB de instantáneas y cachés. Alondra no lanzará nodos nuevos hasta que haya espacio. Aún no se ha parado ningún nodo; a partir de aquí empiezan a fallar. Continúan solos cuando se recupere.".into()));
        let still = MachineCard { still: true, ..unpurged };
        assert_eq!(still.text(Lang::Es).0, "Sigue: 1,2 GB libres ahora mismo");
    }

    #[test]
    fn memory_that_holds_the_queue_with_no_node_working_names_who_holds_it() {
        let held = MachineCard { wired: 8_500_000_000, swap: 8_600_000_000, others: vec![("Browser".into(), 2_100_000_000)], ..card(MachineCause::MemoryHeld, &[]) };
        assert_eq!(MachineCard::from_body(&held.to_body()), Some(held.clone()));
        assert_eq!(held.text(Lang::En), ("Free memory or restart the Mac: the queue cannot start".into(),
            "Memory held by: system 8.5 GB, swap 8.6 GB, Browser 2.1 GB. No node of Alondra is working, so waiting will not free it. Restart the Mac or close those programs; Alondra carries on by itself once there is room.".into()));
        assert_eq!(held.text(Lang::Es).0, "Libera memoria o reinicia el Mac: la cola no puede arrancar");
        assert_eq!(MachineCard { still: true, ..held }.text(Lang::Es).0, "Sigue sin sitio: libera memoria o reinicia el Mac");
    }

    #[test]
    fn a_card_from_before_the_memory_fields_still_reads() {
        let old = MachineCard::from_body(r#"{"cause":"memory_held","disk_free":0}"#).unwrap();
        assert_eq!((old.wired, old.swap, old.others.len()), (0, 0, 0));
        assert!(old.text(Lang::En).1.starts_with("No node of Alondra"));
    }

    #[test]
    fn a_declared_wait_quotes_the_node() {
        let declared = MachineCard { reason: Some("build queue full.".into()), ..card(MachineCause::Declared, &["Quill"]) };
        assert!(declared.text(Lang::En).1.starts_with("A node says: build queue full. Stopped: Quill."));
    }

    #[test]
    fn a_memory_card_left_by_an_earlier_daemon_still_reads_without_asking_to_free_memory() {
        let left = r#"{"cause":"memory","disk_free":0,"memory_free_percent":38,"near_pressure":true,"single_node":true,"top":[["Xcode",3100000000]],"nodes":["Lumo"]}"#;
        let card = MachineCard::from_body(left).expect("an old memory card still reads");
        assert_eq!(card.text(Lang::Es), ("La memoria estuvo al límite".into(), "Parados: Lumo. Continúan solos cuando se recupere.".into()));
        assert!(!card.text(Lang::En).0.contains("Free up"));
    }
}
