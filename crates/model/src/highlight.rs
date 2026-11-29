//! What a view lights up while everything else fades, and which cores, tiles and job rows that lights.

use std::collections::BTreeSet;

use crate::jobs::JobGroup;
use crate::summary::holdings;
use crate::{
    AttemptKey, Cluster, GroupName, Login, Node, NodeName, Occupancies, Owner, PartitionName,
};

/// What the tiles light up while everything else fades.
///
/// # Examples
///
/// ```
/// use glurmo_model::highlight::Highlight;
/// use glurmo_model::Login;
///
/// let otter = Highlight::User(Login("otter".into()));
/// assert_ne!(otter, Highlight::User(Login("heron".into())));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Highlight {
    /// One user's cores and GPUs.
    User(Login),
    /// The cores and GPUs of one group's members.
    Group(GroupName),
    /// The nodes in one partition.
    Partition(PartitionName),
    /// One node.
    Node(NodeName),
    /// The job under the pointer on the tiles. The job list lights its row and scrolls to it.
    Job(AttemptKey),
    /// The jobs in a row of the job list.
    Jobs(BTreeSet<AttemptKey>),
}

impl Highlight {
    /// How much of its color a core keeps when the highlight leaves it out.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::highlight::Highlight;
    ///
    /// assert!(Highlight::FADED < 0.5);
    /// ```
    pub const FADED: f64 = 0.22;

    /// How opaque a node's tile stays when the highlight leaves it out.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::highlight::Highlight;
    ///
    /// assert!(Highlight::FADED_TILE < 1.0);
    /// ```
    pub const FADED_TILE: f64 = 0.3;

    /// Whether `node`'s whole tile fades. A user or job highlight fades cores, not tiles.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::highlight::Highlight;
    /// use glurmo_model::NodeName;
    /// # let node: glurmo_model::Node = serde_json::from_str(r#"{
    /// #     "name": "z1", "partitions": [], "state": "idle", "flags": [], "state_raw": "IDLE",
    /// #     "reason": null, "cpus": 8, "cpus_alloc": 0, "sockets": 1, "cores": 4, "load": null,
    /// #     "mem_mb": 0, "mem_alloc_mb": 0, "mem_free_mb": null, "gpus": 0, "gpus_used": 0,
    /// #     "gpu_model": null, "features": []
    /// # }"#).unwrap();
    ///
    /// assert!(Highlight::Node(NodeName("z2".into())).fades(&node));
    /// assert!(!Highlight::Node(NodeName("z1".into())).fades(&node));
    /// ```
    pub fn fades(&self, node: &Node) -> bool {
        match self {
            Self::User(_) | Self::Group(_) | Self::Job(_) | Self::Jobs(_) => false,
            Self::Partition(partition) => !node.partitions.contains(partition),
            Self::Node(name) => node.name != *name,
        }
    }

    /// The user after the one `current` lights, among those who hold cores or GPUs, most held first.
    /// The first of them when `current` lights none of them, and `None` when no one holds any. A wall
    /// display steps through users with it.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::Cluster;
    /// use glurmo_model::highlight::Highlight;
    ///
    /// let cluster = Cluster::default();
    /// assert_eq!(Highlight::next_holder(&cluster, &cluster.occupancy(), None), None);
    /// ```
    pub fn next_holder(
        cluster: &Cluster,
        occupancy: &Occupancies,
        current: Option<&Self>,
    ) -> Option<Self> {
        let holders: Vec<Self> = holdings(cluster, occupancy)
            .users
            .into_iter()
            .filter(|(_, held)| held.cores + held.gpus > 0)
            .map(|(login, _)| Self::User(login.clone()))
            .collect();
        let at = current
            .and_then(|current| holders.iter().position(|held| held == current))
            .map_or(0, |at| at + 1);
        holders.get(at).or_else(|| holders.first()).cloned()
    }

    /// Whether the core or GPU that `owner` holds keeps its color. Highlights of nodes and partitions
    /// fade tiles instead, so they light every core.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::highlight::Highlight;
    /// use glurmo_model::{AttemptKey, Cluster, JobId, Owner, UnixTime};
    ///
    /// let key = AttemptKey { job: JobId(7), submit: UnixTime(0) };
    /// let other = AttemptKey { job: JobId(8), submit: UnixTime(0) };
    /// let cluster = Cluster::default();
    /// assert!(Highlight::Job(key).lights(&cluster, Owner::Attempt(key)));
    /// assert!(!Highlight::Job(key).lights(&cluster, Owner::Attempt(other)));
    /// assert!(!Highlight::Job(key).lights(&cluster, Owner::Hidden));
    /// ```
    pub fn lights(&self, cluster: &Cluster, owner: Owner) -> bool {
        let (login, key) = match owner {
            Owner::Hidden => (None, None),
            Owner::Attempt(key) => (
                cluster
                    .running
                    .get(&key)
                    .map(|running| &running.attempt.login),
                Some(key),
            ),
        };
        match self {
            Self::User(lit) => login == Some(lit),
            Self::Group(lit) => login
                .and_then(|login| cluster.users.get(login))
                .is_some_and(|user| user.groups.contains(lit)),
            Self::Job(lit) => key == Some(*lit),
            Self::Jobs(lit) => key.is_some_and(|key| lit.contains(&key)),
            Self::Partition(_) | Self::Node(_) => true,
        }
    }
}

/// The jobs a row of the job list stands for, and the nodes they run on.
///
/// # Examples
///
/// ```
/// use glurmo_model::highlight::Members;
///
/// let members = Members::default();
/// assert!(members.keys.is_empty() && members.nodes.is_empty());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Members {
    /// The jobs.
    pub keys: BTreeSet<AttemptKey>,
    /// The nodes they run on.
    pub nodes: BTreeSet<NodeName>,
}

impl Members {
    /// The jobs of `group` and their nodes.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::Cluster;
    /// use glurmo_model::highlight::Members;
    /// use glurmo_model::jobs::{Order, Search, job_groups};
    ///
    /// let cluster = Cluster::default();
    /// let groups = job_groups(&cluster, &Search::default(), Order::default());
    /// assert!(groups.iter().map(Members::of).all(|members| !members.keys.is_empty()));
    /// ```
    pub fn of(group: &JobGroup) -> Self {
        Self {
            keys: group.attempts.iter().map(|attempt| attempt.key).collect(),
            nodes: group
                .attempts
                .iter()
                .flat_map(|attempt| attempt.nodes.iter().cloned())
                .collect(),
        }
    }

    /// Whether the row lights up under `highlight`: its own, or one of its jobs or nodes under the
    /// pointer on the tiles.
    ///
    /// # Examples
    ///
    /// ```
    /// use glurmo_model::highlight::{Highlight, Members};
    /// use glurmo_model::NodeName;
    ///
    /// let members = Members { nodes: [NodeName("z1".into())].into(), ..Members::default() };
    /// assert!(members.lit_by(Some(&Highlight::Node(NodeName("z1".into())))));
    /// assert!(!members.lit_by(None));
    /// ```
    pub fn lit_by(&self, highlight: Option<&Highlight>) -> bool {
        match highlight {
            Some(Highlight::Job(key)) => self.keys.contains(key),
            Some(Highlight::Node(node)) => self.nodes.contains(node),
            Some(Highlight::Jobs(keys)) => *keys == self.keys,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeState;

    fn node(name: &str, partitions: &[&str]) -> Node {
        Node {
            name: NodeName(name.into()),
            partitions: partitions
                .iter()
                .map(|partition| PartitionName((*partition).into()))
                .collect(),
            state: NodeState::Idle,
            flags: Vec::new(),
            state_raw: "IDLE".into(),
            reason: None,
            cpus: 8,
            cpus_alloc: 0,
            sockets: 2,
            cores: 4,
            load: None,
            mem_mb: 0,
            mem_alloc_mb: 0,
            mem_free_mb: None,
            gpus: 0,
            gpus_used: 0,
            gpu_model: None,
            features: Vec::new(),
        }
    }

    #[test]
    fn partition_and_node_highlights_fade_the_tiles_they_leave_out() {
        let inside = node("z1", &["long"]);
        let outside = node("z2", &[]);
        let partition = Highlight::Partition(PartitionName("long".into()));
        assert!(!partition.fades(&inside));
        assert!(partition.fades(&outside));
        let one = Highlight::Node(NodeName("z2".into()));
        assert!(one.fades(&inside));
        assert!(!one.fades(&outside));
        assert!(!Highlight::User(Login("otter".into())).fades(&outside));
    }
}
