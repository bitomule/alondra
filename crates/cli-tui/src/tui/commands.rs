// implements: tui-commands
//! The command line: what is typed after «:» opens a screen, by its Spanish or its English name.
use super::*;

impl App {
    pub(super) fn run_command(&mut self, line: &str) -> Flow {
        match line {
            "" => {}
            "q" | "q!" => return self.press(leave::key()),
            "qa" | "qa!" | "quit" | "wq" | "x" => return Flow::Quit,
            "h" | "help" => {
                self.help = true;
                self.help_scroll = 0;
            }
            "inbox" | "bandeja" | "i" => {
                self.close_reading();
                self.show(Screen::Inbox);
            }
            "tasks" | "tareas" | "t" => {
                self.close_reading();
                self.show(Screen::Tasks);
            }
            "settings" | "ajustes" | "mcp" => {
                self.close_reading();
                self.open_mcp_servers((line == "mcp").then_some(super::mcp_servers::Detail::Servers));
            }
            "report" | "informe" => {
                self.close_reading();
                self.open_crash_report("other");
            }
            "metrics" | "métricas" | "metricas" => {
                self.close_reading();
                self.open_metrics();
            }
            n if n.parse::<usize>().is_ok_and(|n| n > 0) && self.reader.is_none() => {
                let i = n.parse::<isize>().unwrap_or(1) - 1;
                self.move_inbox(i);
            }
            other => self.fail(trf!(
                "Not a command: {other}  (try :q, :help, :inbox, :tasks, :settings, :report, :<number>)",
                "No es un comando: {other}  (prueba :q, :help, :bandeja, :tareas, :ajustes, :informe, :<número>)"
            )),
        }
        Flow::Go
    }
}
