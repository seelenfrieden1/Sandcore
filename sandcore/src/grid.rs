//! Tiles the game windows of the `games` workspace in an even grid through Sway's IPC.
use crate::systemd::output;
use crate::Result;
use serde::Deserialize;
use std::io::BufReader;
use std::process::{Command, Stdio};
use std::time::Duration;

/// The app id `horizon-client` gives its window on Wayland.
const APP_ID: &str = "horizon";
const WORKSPACE: &str = "games";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Debug, Deserialize)]
struct Node {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
    name: Option<String>,
    app_id: Option<String>,
    rect: Rect,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    floating_nodes: Vec<Node>,
}

impl Node {
    fn children(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().chain(&self.floating_nodes)
    }
    fn workspace(&self) -> Option<&Node> {
        if self.kind == "workspace" && self.name.as_deref() == Some(WORKSPACE) {
            return Some(self);
        }
        self.children().find_map(Node::workspace)
    }
    fn games(&self, found: &mut Vec<i64>) {
        if self.app_id.as_deref() == Some(APP_ID) {
            found.push(self.id);
        }
        self.children().for_each(|n| n.games(found));
    }
}

/// Splits `width` x `height` into `count` cells, relative to the workspace. The number of columns
/// is the one that gives a 16:9 picture the most room.
pub fn cells(count: usize, width: i32, height: i32) -> Vec<Rect> {
    let Ok(n) = i32::try_from(count) else {
        return Vec::new();
    };
    let rows_for = |cols: i32| (n + cols - 1) / cols;
    let Some(cols) = (1..=n).max_by_key(|&cols| {
        let (w, h) = (width / cols, height / rows_for(cols));
        ((w * 9).min(h * 16), -cols)
    }) else {
        return Vec::new();
    };
    let rows = rows_for(cols);
    (0..n)
        .map(|i| {
            let (col, row) = (i % cols, i / cols);
            // Edges from the whole width, so rounding never leaves a gap.
            let (x, y) = (width * col / cols, height * row / rows);
            Rect {
                x,
                y,
                width: width * (col + 1) / cols - x,
                height: height * (row + 1) / rows - y,
            }
        })
        .collect()
}

fn commands(tree: &str) -> Result<Option<String>> {
    let tree: Node = serde_json::from_str(tree).map_err(|e| format!("swaymsg: {e}"))?;
    let Some(workspace) = tree.workspace() else {
        return Ok(None);
    };
    let mut games = Vec::new();
    workspace.games(&mut games);
    games.sort_unstable();
    let Rect { width, height, .. } = workspace.rect;
    let text: Vec<String> = games
        .iter()
        .zip(cells(games.len(), width, height))
        .map(|(id, c)| {
            format!(
                "[con_id={id}] floating enable, border none, resize set width {} px height {} px, \
                 move position {} px {} px",
                c.width, c.height, c.x, c.y
            )
        })
        .collect();
    Ok((!text.is_empty()).then(|| text.join("; ")))
}

pub fn arrange() -> Result<()> {
    if let Some(commands) = commands(&output("swaymsg", &["-r", "-t", "get_tree"])?)? {
        output("swaymsg", &["-q", "--", &commands])?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct Event {
    change: String,
}

/// Arranges now and whenever a window opens or closes, until Sway ends.
pub fn watch() -> Result<()> {
    let mut events = Command::new("swaymsg")
        .args(["-r", "-m", "-t", "subscribe", "[\"window\"]"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("swaymsg: {e}"))?;
    let stdout = events.stdout.take().ok_or("swaymsg has no output")?;
    arrange()?;
    for event in serde_json::Deserializer::from_reader(BufReader::new(stdout)).into_iter::<Event>()
    {
        let event = event.map_err(|e| format!("swaymsg: {e}"))?;
        if matches!(event.change.as_str(), "new" | "close") {
            // Sway sends "new" before its window rules have moved the window.
            std::thread::sleep(Duration::from_millis(150));
            if let Err(e) = arrange() {
                eprintln!("sandcore grid: {e}");
            }
        }
    }
    let _ = events.wait();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_for_common_counts() {
        let shape = |n| {
            let c = cells(n, 1920, 1080);
            let mut xs: Vec<_> = c.iter().map(|r| r.x).collect();
            let mut ys: Vec<_> = c.iter().map(|r| r.y).collect();
            xs.sort_unstable();
            xs.dedup();
            ys.sort_unstable();
            ys.dedup();
            (xs.len(), ys.len())
        };
        assert_eq!(shape(1), (1, 1));
        assert_eq!(shape(4), (2, 2));
        assert_eq!(shape(8), (3, 3));
        assert_eq!(shape(9), (3, 3));
        assert_eq!(cells(0, 1920, 1080), Vec::new());
    }

    #[test]
    fn full_rows_cover_the_width_and_never_overlap() {
        for n in 1..=16 {
            let c = cells(n, 1919, 1053);
            for (i, a) in c.iter().enumerate() {
                assert!(a.width > 0 && a.height > 0);
                assert!(a.x + a.width <= 1919 && a.y + a.height <= 1053);
                for b in &c[i + 1..] {
                    let apart = a.x + a.width <= b.x
                        || b.x + b.width <= a.x
                        || a.y + a.height <= b.y
                        || b.y + b.height <= a.y;
                    assert!(apart, "{n}: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn only_games_on_the_games_workspace_move() {
        let rect = r#""rect":{"x":0,"y":0,"width":1000,"height":500}"#;
        let window = |id: i32, app: &str| {
            format!(r#"{{"id":{id},"type":"con","name":"w","app_id":"{app}",{rect}}}"#)
        };
        let tree = format!(
            r#"{{"id":1,"type":"root","name":"root",{rect},"nodes":[
                {{"id":2,"type":"workspace","name":"1",{rect},"nodes":[{}]}},
                {{"id":3,"type":"workspace","name":"games",{rect},"nodes":[{}],"floating_nodes":[{}]}}]}}"#,
            window(10, "horizon"),
            window(12, "foot"),
            window(11, "horizon"),
        );
        let text = commands(&tree).unwrap().unwrap();
        assert_eq!(text.matches("con_id").count(), 1);
        assert!(text.contains("[con_id=11]") && text.contains("width 1000 px height 500 px"));
    }
}
