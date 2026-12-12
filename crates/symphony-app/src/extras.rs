//! Extra tools (docs/plans/extra-tools.md): additions people make and share
//! on GitHub, installed on purpose, labelled, and removable. Phase 1 has
//! node groups (data only: built-in nodes, their settings, keys and
//! connections). Symphony's own AI models are listed beside them.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use eframe::egui;

use serde::{Deserialize, Serialize};
use symphony_core::graph::{Link, Node, NodeId, NodeKey, NodeKind};
use symphony_core::history::Edit;
use symphony_core::node_group::GroupId;

use crate::session::Session;

/// The file at the root of an extra's repository.
pub const MANIFEST: &str = "symphony-extra.json";
/// The GitHub topic that makes a repository an extra.
pub const TOPIC: &str = "symphony-extra";
/// The kind of a shared node group.
pub const NODE_GROUP: &str = "node-group";
/// Where a node group extra keeps its nodes.
pub const GROUP_FILE: &str = "group.json";
/// The kind of a node written in code.
pub const NODE: &str = "node";
/// Where a node extra keeps its code.
pub const CODE_FILE: &str = "code.glsl";
/// Extras Symphony has reviewed, each at one commit.
const APPROVED_URL: &str =
    "https://raw.githubusercontent.com/tdemers218/symphony/main/extras/approved.json";
/// Where an install from GitHub records what it came from.
const SOURCE: &str = "source.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub licence: String,
    #[serde(default)]
    pub uses_ai: bool,
    /// The Symphony version it was made with.
    #[serde(default)]
    pub symphony: String,
    #[serde(default)]
    pub files: Vec<String>,
}

impl Manifest {
    /// What this kind is, in words, or None for a kind this Symphony
    /// can't use yet.
    pub fn kind_title(&self) -> Option<&'static str> {
        match self.kind.as_str() {
            NODE_GROUP => Some("Node group"),
            NODE => Some("Node"),
            _ => None,
        }
    }
}

/// Where an installed extra came from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// "owner/name" on GitHub; empty when added from a folder.
    #[serde(default)]
    pub repo: String,
    /// The reviewed commit it was installed at, when it was approved.
    #[serde(default)]
    pub approved: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub source: Source,
}

/// A node in a shared group, with its settings, keys and place.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedNode {
    pub name: String,
    pub kind: NodeKind,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<u32, NodeKey>,
    /// Relative to the group's top-left node.
    pub position: [f32; 2],
}

/// A shared node group: its nodes and the connections between them, as
/// [from, to, port] indices into `nodes`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupFile {
    pub format: u32,
    pub name: String,
    pub nodes: Vec<SharedNode>,
    pub links: Vec<[usize; 3]>,
}

/// Symphony's folder for installed extras.
pub fn dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Symphony").join("extras"))
}

/// Every installed extra, by name.
pub fn installed() -> Vec<Installed> {
    let Some(root) = dir() else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out: Vec<Installed> = entries
        .flatten()
        .filter_map(|entry| read_installed(&entry.path()))
        .collect();
    out.sort_by(|a, b| {
        a.manifest
            .name
            .to_lowercase()
            .cmp(&b.manifest.name.to_lowercase())
    });
    out
}

fn read_installed(path: &Path) -> Option<Installed> {
    let manifest = std::fs::read_to_string(path.join(MANIFEST)).ok()?;
    let manifest: Manifest = serde_json::from_str(&manifest).ok()?;
    let source = std::fs::read_to_string(path.join(SOURCE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    Some(Installed {
        dir: path.to_path_buf(),
        manifest,
        source,
    })
}

/// Remove an installed extra. Scenes that used it keep their nodes.
pub fn remove(extra: &Installed) -> Result<(), String> {
    let root = dir().ok_or("There's no extras folder.")?;
    // Only ever a folder directly inside the extras folder.
    if extra.dir.parent() != Some(root.as_path()) {
        return Err("That extra isn't in Symphony's extras folder.".into());
    }
    std::fs::remove_dir_all(&extra.dir).map_err(|e| format!("Couldn't remove it ({e})."))
}

/// A file name from a manifest, safe to join onto a folder: one plain name,
/// no folders, no "..".
fn safe_name(name: &str) -> Option<&str> {
    let ok = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && name != MANIFEST
        && name != SOURCE;
    ok.then_some(name)
}

/// A folder name for an extra: letters, digits and dashes.
fn folder_name(text: &str) -> String {
    let name: String = text
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let name = name.trim_matches('-').to_lowercase();
    if name.is_empty() {
        "extra".into()
    } else {
        name
    }
}

/// Whether a node can go into a shared group. Drawings belong to a scene,
/// the camera is the scene's own, and rigs need their drawings, so those
/// stay out for now.
pub fn shareable(kind: &NodeKind) -> bool {
    !matches!(
        kind,
        NodeKind::Drawing { .. }
            | NodeKind::Display
            | NodeKind::Write
            | NodeKind::Skeleton(_)
            | NodeKind::Bone(_)
    )
}

/// The nodes of `group` (and the groups inside it) as a shareable file.
pub fn from_group(s: &Session, group: GroupId) -> Result<GroupFile, String> {
    let graph = &s.doc.graph;
    let groups = &s.doc.node_groups;
    let ids: Vec<NodeId> = graph
        .nodes()
        .filter(|(id, _)| groups.contains(group, *id))
        .map(|(id, _)| id)
        .collect();
    if ids.is_empty() {
        return Err("This group is empty.".into());
    }
    if let Some((_, node)) = graph
        .nodes()
        .find(|(id, node)| ids.contains(id) && !shareable(&node.kind))
    {
        return Err(format!(
            "{} can't be shared yet: shared groups hold pegs, effects, composites and \
             Smart Charts, not drawings, rigs or the camera.",
            node.name
        ));
    }
    let position = |id: NodeId| s.doc.node_positions.get(&id).copied().unwrap_or([0.0; 2]);
    let left = ids
        .iter()
        .map(|&id| position(id)[0])
        .fold(f32::MAX, f32::min);
    let top = ids
        .iter()
        .map(|&id| position(id)[1])
        .fold(f32::MAX, f32::min);
    let nodes = ids
        .iter()
        .filter_map(|&id| {
            let node = graph.node(id)?;
            let at = position(id);
            Some(SharedNode {
                name: node.name.clone(),
                kind: node.kind.clone(),
                enabled: node.enabled,
                keys: graph.keys(id).cloned().unwrap_or_default(),
                position: [at[0] - left, at[1] - top],
            })
        })
        .collect();
    let index = |id: NodeId| ids.iter().position(|&x| x == id);
    let links = graph
        .links()
        .iter()
        .filter_map(|l| Some([index(l.from)?, index(l.to)?, l.port]))
        .collect();
    Ok(GroupFile {
        format: 1,
        name: groups.get(group).map_or("Group".into(), |g| g.name.clone()),
        nodes,
        links,
    })
}

/// Write a node group extra into `folder`, ready to put on GitHub.
pub fn save(folder: &Path, manifest: &Manifest, group: &GroupFile) -> Result<PathBuf, String> {
    let target = folder.join(folder_name(&manifest.name));
    std::fs::create_dir_all(&target).map_err(|e| format!("Couldn't make the folder ({e})."))?;
    let write = |name: &str, text: String| {
        std::fs::write(target.join(name), text).map_err(|e| format!("Couldn't save {name} ({e})."))
    };
    write(
        MANIFEST,
        serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?,
    )?;
    write(
        GROUP_FILE,
        serde_json::to_string_pretty(group).map_err(|e| e.to_string())?,
    )?;
    Ok(target)
}

/// The code of an installed node extra.
pub fn load_code(extra: &Installed) -> Result<String, String> {
    std::fs::read_to_string(extra.dir.join(CODE_FILE))
        .map_err(|e| format!("Couldn't read {} ({e}).", extra.manifest.name))
}

/// Write an extra's manifest and files into a new folder in `folder`.
pub fn save_files(
    folder: &Path,
    manifest: &Manifest,
    files: &[(&str, String)],
) -> Result<PathBuf, String> {
    let target = folder.join(folder_name(&manifest.name));
    std::fs::create_dir_all(&target).map_err(|e| format!("Couldn't make the folder ({e})."))?;
    let write = |name: &str, text: &str| {
        std::fs::write(target.join(name), text).map_err(|e| format!("Couldn't save {name} ({e})."))
    };
    write(
        MANIFEST,
        &serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?,
    )?;
    for (name, text) in files {
        write(name, text)?;
    }
    Ok(target)
}

/// The nodes of an installed node group extra.
pub fn load_group(extra: &Installed) -> Result<GroupFile, String> {
    let text = std::fs::read_to_string(extra.dir.join(GROUP_FILE))
        .map_err(|e| format!("Couldn't read {} ({e}).", extra.manifest.name))?;
    parse_group(&text)
}

fn parse_group(text: &str) -> Result<GroupFile, String> {
    let group: GroupFile =
        serde_json::from_str(text).map_err(|e| format!("This node group can't be read ({e})."))?;
    if group.format != 1 {
        return Err("This node group needs a newer Symphony.".into());
    }
    if let Some(node) = group.nodes.iter().find(|n| !shareable(&n.kind)) {
        return Err(format!("{} isn't allowed in a shared group.", node.name));
    }
    let n = group.nodes.len();
    if group.links.iter().any(|[a, b, _]| *a >= n || *b >= n) {
        return Err("This node group's connections don't match its nodes.".into());
    }
    Ok(group)
}

/// Add a shared group's nodes to the scene, grouped, at `at` in the Node
/// view: one undo step.
pub fn insert(s: &mut Session, group: &GroupFile, at: [f32; 2]) {
    let first = s.doc.graph.next_id().0;
    let id = |i: usize| NodeId(first + i);
    let mut edits: Vec<Edit> = group
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| Edit::AddNode {
            id: id(i),
            node: Node {
                name: n.name.clone(),
                kind: n.kind.clone(),
                enabled: n.enabled,
            },
            position: [at[0] + n.position[0], at[1] + n.position[1]],
        })
        .collect();
    if !group.links.is_empty() {
        let before = s.doc.graph.links().to_vec();
        let mut after = before.clone();
        after.extend(group.links.iter().map(|&[from, to, port]| Link {
            from: id(from),
            to: id(to),
            port,
        }));
        edits.push(Edit::RewireNodes {
            before,
            after,
            was_custom: s.doc.custom_wiring,
        });
    }
    for (i, n) in group.nodes.iter().enumerate() {
        if !n.keys.is_empty() {
            edits.push(Edit::SetNodeKeys {
                id: id(i),
                before: BTreeMap::new(),
                after: n.keys.clone(),
            });
        }
    }
    let ids: Vec<NodeId> = (0..group.nodes.len()).map(id).collect();
    let mut groups = s.doc.node_groups.clone();
    let made = groups.group(&ids, &[], None, at);
    if let Some(g) = groups.groups.get_mut(&made) {
        g.name.clone_from(&group.name);
    }
    edits.push(Edit::SetNodeGroups {
        before: Box::new(s.doc.node_groups.clone()),
        after: Box::new(groups),
    });
    s.history
        .apply(&mut s.doc, &format!("Add {}", group.name), edits);
}

/// Install an extra from a folder on this computer (for authors trying
/// theirs before publishing).
pub fn install_folder(from: &Path) -> Result<Installed, String> {
    let text = std::fs::read_to_string(from.join(MANIFEST))
        .map_err(|_| format!("That folder has no {MANIFEST}."))?;
    let files: Vec<(String, Vec<u8>)> = {
        let manifest = check_manifest(&text)?;
        manifest
            .files
            .iter()
            .map(|name| {
                let name = safe_name(name).ok_or(format!("{name} isn't a plain file name."))?;
                let bytes = std::fs::read(from.join(name))
                    .map_err(|e| format!("Couldn't read {name} ({e})."))?;
                Ok((name.to_owned(), bytes))
            })
            .collect::<Result<_, String>>()?
    };
    write_install(&text, &files, &Source::default())
}

fn check_manifest(text: &str) -> Result<Manifest, String> {
    let manifest: Manifest =
        serde_json::from_str(text).map_err(|e| format!("{MANIFEST} can't be read ({e})."))?;
    if manifest.kind_title().is_none() {
        return Err(format!(
            "{} is a kind of extra ({}) this Symphony can't use yet.",
            manifest.name, manifest.kind
        ));
    }
    if manifest.kind == NODE_GROUP && !manifest.files.iter().any(|f| f == GROUP_FILE) {
        return Err(format!("A node group needs a {GROUP_FILE}."));
    }
    if manifest.kind == NODE && !manifest.files.iter().any(|f| f == CODE_FILE) {
        return Err(format!("A node needs its code in {CODE_FILE}."));
    }
    Ok(manifest)
}

fn write_install(
    manifest_text: &str,
    files: &[(String, Vec<u8>)],
    source: &Source,
) -> Result<Installed, String> {
    let manifest = check_manifest(manifest_text)?;
    if manifest.kind == NODE_GROUP {
        let group = files
            .iter()
            .find(|(name, _)| name == GROUP_FILE)
            .ok_or(format!("A node group needs a {GROUP_FILE}."))?;
        parse_group(&String::from_utf8_lossy(&group.1))?;
    }
    if manifest.kind == NODE {
        let code = files
            .iter()
            .find(|(name, _)| name == CODE_FILE)
            .ok_or(format!("A node needs its code in {CODE_FILE}."))?;
        // Code that doesn't run isn't installed.
        symphony_code::compile(&String::from_utf8_lossy(&code.1))
            .map_err(|e| format!("{}'s code has a mistake: {e}", manifest.name))?;
    }
    let root = dir().ok_or("There's no extras folder.")?;
    let name = if source.repo.is_empty() {
        folder_name(&manifest.name)
    } else {
        folder_name(&source.repo)
    };
    let target = root.join(name);
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| format!("Couldn't replace it ({e})."))?;
    }
    std::fs::create_dir_all(&target).map_err(|e| format!("Couldn't make its folder ({e})."))?;
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(target.join(name), bytes).map_err(|e| format!("Couldn't save {name} ({e})."))
    };
    write(MANIFEST, manifest_text.as_bytes())?;
    for (name, bytes) in files {
        write(name, bytes)?;
    }
    write(
        SOURCE,
        serde_json::to_string_pretty(source)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )?;
    read_installed(&target).ok_or("It installed, but can't be read back.".into())
}

// ---- GitHub ---------------------------------------------------------------

/// An extra found on GitHub.
#[derive(Clone, Debug)]
pub struct Listing {
    pub repo: String,
    pub description: String,
    pub stars: u64,
    pub url: String,
    branch: String,
    /// The reviewed commit, when Symphony has approved it.
    pub approved: Option<String>,
}

fn agent() -> ureq::Agent {
    use std::time::Duration;
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(60)))
            .build(),
    )
}

/// A small download (at most `limit` bytes).
fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let response = agent()
        .get(url)
        // A generic name: nothing about who is asking.
        .header("User-Agent", "Symphony")
        .call()
        .map_err(|e| format!("Couldn't reach GitHub ({e}). Check your connection."))?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("The download broke off ({e})."))?;
    Ok(bytes)
}

#[derive(Deserialize)]
struct Approved {
    repo: String,
    commit: String,
}

/// Search GitHub for extras, most starred first, marking the approved ones.
pub fn search() -> Result<Vec<Listing>, String> {
    #[derive(Deserialize)]
    struct Page {
        items: Vec<Repo>,
    }
    #[derive(Deserialize)]
    struct Repo {
        full_name: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        stargazers_count: u64,
        html_url: String,
        default_branch: String,
    }
    let url = format!(
        "https://api.github.com/search/repositories?q=topic:{TOPIC}&sort=stars&per_page=50"
    );
    let page: Page = serde_json::from_slice(&fetch(&url, 4 << 20)?)
        .map_err(|e| format!("GitHub's answer can't be read ({e})."))?;
    // No list yet (or offline for it) just means nothing is approved.
    let approved: Vec<Approved> = fetch(APPROVED_URL, 1 << 20)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    Ok(page
        .items
        .into_iter()
        .map(|r| Listing {
            approved: approved
                .iter()
                .find(|a| a.repo.eq_ignore_ascii_case(&r.full_name))
                .map(|a| a.commit.clone()),
            repo: r.full_name,
            description: r.description.unwrap_or_default(),
            stars: r.stargazers_count,
            url: r.html_url,
            branch: r.default_branch,
        })
        .collect())
}

/// Install a listing: the reviewed commit when approved, else its default
/// branch as it is now.
pub fn install(listing: &Listing) -> Result<Installed, String> {
    let at = listing.approved.as_deref().unwrap_or(&listing.branch);
    let raw = |name: &str| {
        format!(
            "https://raw.githubusercontent.com/{}/{at}/{name}",
            listing.repo
        )
    };
    let manifest_bytes = fetch(&raw(MANIFEST), 1 << 20)?;
    let text = String::from_utf8(manifest_bytes).map_err(|_| format!("{MANIFEST} isn't text."))?;
    let manifest = check_manifest(&text)?;
    let files = manifest
        .files
        .iter()
        .map(|name| {
            let name = safe_name(name).ok_or(format!("{name} isn't a plain file name."))?;
            Ok((name.to_owned(), fetch(&raw(name), 32 << 20)?))
        })
        .collect::<Result<Vec<_>, String>>()?;
    write_install(
        &text,
        &files,
        &Source {
            repo: listing.repo.clone(),
            approved: listing.approved.clone(),
        },
    )
}

/// GitHub work in the background, so the window never waits on it.
#[derive(Default)]
pub struct Browser {
    pub results: Option<Vec<Listing>>,
    pub error: Option<String>,
    searching: Option<Receiver<Result<Vec<Listing>, String>>>,
    installing: Option<(String, Receiver<Result<Installed, String>>)>,
    /// Set when the installed list changed and the app should re-read it.
    pub changed: bool,
}

impl Browser {
    pub fn busy(&self) -> bool {
        self.searching.is_some() || self.installing.is_some()
    }

    pub fn installing(&self) -> Option<&str> {
        self.installing.as_ref().map(|(repo, _)| repo.as_str())
    }

    pub fn search(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(search());
            ctx.request_repaint();
        });
        self.searching = Some(rx);
        self.error = None;
    }

    pub fn install(&mut self, ctx: &egui::Context, listing: Listing) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let repo = listing.repo.clone();
        std::thread::spawn(move || {
            let _ = tx.send(install(&listing));
            ctx.request_repaint();
        });
        self.installing = Some((repo, rx));
        self.error = None;
    }

    /// Pick up finished work.
    pub fn poll(&mut self) {
        if let Some(rx) = &self.searching {
            if let Ok(result) = rx.try_recv() {
                self.searching = None;
                match result {
                    Ok(list) => self.results = Some(list),
                    Err(e) => self.error = Some(e),
                }
            }
        }
        if let Some((_, rx)) = &self.installing {
            if let Ok(result) = rx.try_recv() {
                self.installing = None;
                match result {
                    Ok(_) => self.changed = true,
                    Err(e) => self.error = Some(e),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_file_names_cannot_leave_the_extra_folder() {
        for bad in ["../x", "a/b", "a\\b", "..", "", MANIFEST, SOURCE, "c:x"] {
            assert!(safe_name(bad).is_none(), "{bad}");
        }
        assert_eq!(safe_name("group.json"), Some("group.json"));
    }

    #[test]
    fn a_group_with_a_drawing_or_bad_links_is_refused() {
        let drawing = GroupFile {
            format: 1,
            name: "x".into(),
            nodes: vec![SharedNode {
                name: "Art".into(),
                kind: NodeKind::Drawing {
                    column: symphony_core::id::Id(0),
                },
                enabled: true,
                keys: BTreeMap::new(),
                position: [0.0; 2],
            }],
            links: vec![],
        };
        assert!(parse_group(&serde_json::to_string(&drawing).unwrap()).is_err());
        let loose = GroupFile {
            nodes: vec![SharedNode {
                kind: NodeKind::Composite,
                ..drawing.nodes[0].clone()
            }],
            links: vec![[0, 3, 0]],
            ..drawing
        };
        assert!(parse_group(&serde_json::to_string(&loose).unwrap()).is_err());
    }

    #[test]
    fn a_shared_group_comes_back_as_one_undoable_group() {
        let mut s = Session::new_scene();
        let peg = NodeId(s.doc.graph.next_id().0);
        let composite = NodeId(peg.0 + 1);
        let group = GroupFile {
            format: 1,
            name: "Soft glow".into(),
            nodes: vec![
                SharedNode {
                    name: "Peg".into(),
                    kind: NodeKind::Peg(Default::default()),
                    enabled: true,
                    keys: BTreeMap::new(),
                    position: [0.0, 0.0],
                },
                SharedNode {
                    name: "Composite".into(),
                    kind: NodeKind::Composite,
                    enabled: true,
                    keys: BTreeMap::new(),
                    position: [0.0, 80.0],
                },
            ],
            links: vec![[0, 1, 0]],
        };
        let text = serde_json::to_string(&group).unwrap();
        let group = parse_group(&text).unwrap();
        insert(&mut s, &group, [400.0, 300.0]);
        assert!(s.doc.graph.node(peg).is_some() && s.doc.graph.node(composite).is_some());
        assert_eq!(s.doc.graph.input(composite, 0), Some(peg));
        let g = s.doc.node_groups.group_of(peg).unwrap();
        assert_eq!(s.doc.node_groups.get(g).unwrap().name, "Soft glow");
        // And out again, the same shape.
        let back = from_group(&s, g).unwrap();
        assert_eq!(back.nodes.len(), 2);
        assert_eq!(back.links, vec![[0, 1, 0]]);
        s.undo();
        assert!(s.doc.graph.node(peg).is_none());
    }
}
