//! What a tooltip on a tile says: the job that holds a core or GPU, or the node and who holds its cores.

use std::collections::BTreeMap;

use crate::tiles::{Spot, owner_at};
use crate::units::{gigabytes, load, since, span};
use crate::{Attempt, Cluster, JobState, Node, Occupancies, Occupancy, Owner};

/// The most holders a node's tooltip lists.
const HOLDERS: usize = 6;

/// A tooltip's heading over labeled lines.
///
/// # Examples
///
/// ```
/// use glurmo_model::tip::Tip;
///
/// let tip = Tip { head: "z1".into(), rows: vec![("state".into(), "idle".into())] };
/// assert_eq!(tip.rows.len(), 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tip {
    /// The node, and the core or GPU.
    pub head: String,
    /// Each line's label and value.
    pub rows: Vec<(String, String)>,
}

impl Tip {
    /// What to say about `spot` on `node`.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::Cluster;
    /// use glurmo_model::tiles::Spot;
    /// use glurmo_model::tip::Tip;
    /// # let node: glurmo_model::Node = serde_json::from_str(r#"{
    /// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": 0.5,
    /// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#).unwrap();
    ///
    /// let cluster = Cluster { nodes: vec![node.clone()], ..Cluster::default() };
    /// let tip = Tip::of(&cluster, &cluster.occupancy(), &node, Spot::Core(2));
    /// assert_eq!(tip.head, "z1 · core 2");
    /// assert_eq!(tip.rows[0], ("state".to_owned(), "idle".to_owned()));
    /// ```
    pub fn of(cluster: &Cluster, occupancy: &Occupancies, node: &Node, spot: Spot) -> Self {
        let cells = occupancy.get(&node.name);
        let what = match spot {
            Spot::Core(i) => format!(" · core {i}"),
            Spot::Gpu(i) => format!(" · gpu {i}"),
            Spot::Tile => String::new(),
        };
        let rows = match owner_at(occupancy, node, spot) {
            Some(Owner::Attempt(key)) => cluster.running.get(&key).map_or_else(
                || vec![row("job", "ended")],
                |running| job(cluster, cells, &running.attempt, Owner::Attempt(key)),
            ),
            Some(Owner::Hidden) => vec![row("job", "hidden by the scheduler")],
            None => self::node(cluster, cells, node),
        };
        Self {
            head: format!("{}{what}", node.name.0),
            rows,
        }
    }
}

fn row(label: &str, value: impl Into<String>) -> (String, String) {
    (label.to_owned(), value.into())
}

/// The job `attempt`, which holds cells on this node as `owner`.
fn job(
    cluster: &Cluster,
    cells: Option<&Occupancy>,
    attempt: &Attempt,
    owner: Owner,
) -> Vec<(String, String)> {
    let at = cluster.at.unwrap_or_default();
    let here = cells.map_or(0, |cells| {
        cells
            .cores
            .iter()
            .filter(|cell| **cell == Some(owner))
            .count()
    });
    let mut rows = vec![
        row("job", attempt.printed_id()),
        row("user", cluster.display_name(&attempt.login).to_owned()),
    ];
    if let Some(partition) = attempt.partitions.first() {
        rows.push(row("partition", partition.0.clone()));
    }
    rows.push(row("cores here", here.to_string()));
    if attempt.nodes.len() > 1 {
        rows.push(row("nodes", attempt.nodes.len().to_string()));
    }
    if attempt.gpus > 0 {
        rows.push(row("gpus", attempt.gpus.to_string()));
    }
    if let Some(start) = attempt.start {
        rows.push(row("running", since(start, at)));
        if attempt.state == JobState::Suspended {
            rows.push(row("state", "suspended".to_owned()));
        } else if let Some(limit) = attempt.time_limit_s {
            rows.push(row("left", span(start.0 + limit.cast_signed() - at.0)));
        }
    }
    rows
}

/// The node's state, load and memory, why it is out, and who holds the most of its cores.
fn node(cluster: &Cluster, cells: Option<&Occupancy>, node: &Node) -> Vec<(String, String)> {
    let mut rows = vec![row("state", node.state_raw.to_lowercase())];
    if let Some(value) = node.load {
        rows.push(row("load", load(value)));
    }
    if let Some(free) = node.mem_free_mb {
        rows.push(row("mem free", gigabytes(free)));
    }
    if let Some(reason) = &node.reason {
        rows.push(row("reason", reason.clone()));
    }
    let mut held: BTreeMap<String, usize> = BTreeMap::new();
    for owner in cells.iter().flat_map(|cells| cells.cores.iter().flatten()) {
        let holder = match owner {
            Owner::Attempt(key) => cluster.running.get(key).map_or_else(
                || "ended".to_owned(),
                |running| cluster.display_name(&running.attempt.login).to_owned(),
            ),
            Owner::Hidden => "hidden".to_owned(),
        };
        *held.entry(holder).or_default() += 1;
    }
    let mut held: Vec<_> = held.into_iter().collect();
    held.sort_by_key(|(_, cores)| std::cmp::Reverse(*cores));
    rows.extend(
        held.into_iter()
            .take(HOLDERS)
            .map(|(holder, cores)| (holder, format!("{cores} cores"))),
    );
    rows
}
