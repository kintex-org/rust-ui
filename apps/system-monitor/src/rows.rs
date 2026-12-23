//! Which processes the table shows, and in which order.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::sample::{Process, ProcessKey};

/// A sortable column of the process table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    Name,
    Cpu,
    Memory,
    Time,
    Pid,
    User,
}

impl Column {
    /// The header text.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Name => "Process",
            Self::Cpu => "CPU %",
            Self::Memory => "Memory",
            Self::Time => "CPU time",
            Self::Pid => "PID",
            Self::User => "User",
        }
    }

    /// The name used in spoken labels.
    pub(crate) fn spoken(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Cpu => "CPU",
            Self::Memory => "memory",
            Self::Time => "CPU time",
            Self::Pid => "PID",
            Self::User => "user",
        }
    }

    /// Whether the largest value comes first when the column is picked.
    fn starts_descending(self) -> bool {
        matches!(self, Self::Cpu | Self::Memory | Self::Time)
    }
}

/// The sort order of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self::by(Column::Cpu)
    }
}

impl Sort {
    /// The order a column starts with.
    pub(crate) fn by(column: Column) -> Self {
        Self {
            column,
            descending: column.starts_descending(),
        }
    }

    /// The order after the header of `column` was pressed.
    pub(crate) fn pressed(self, column: Column) -> Self {
        if self.column == column {
            Self {
                column,
                descending: !self.descending,
            }
        } else {
            Self::by(column)
        }
    }

    fn compare(self, a: &Process, b: &Process) -> Ordering {
        fn lower(text: &str) -> impl Iterator<Item = char> + '_ {
            text.chars().flat_map(char::to_lowercase)
        }
        let order = match self.column {
            Column::Name => lower(&a.info.name).cmp(lower(&b.info.name)),
            Column::User => lower(&a.info.user).cmp(lower(&b.info.user)),
            Column::Cpu => a.cpu.unwrap_or(-1.0).total_cmp(&b.cpu.unwrap_or(-1.0)),
            Column::Memory => a.info.memory.cmp(&b.info.memory),
            Column::Time => a.info.cpu_time.cmp(&b.info.cpu_time),
            Column::Pid => a.info.key.pid.cmp(&b.info.key.pid),
        };
        let order = if self.descending {
            order.reverse()
        } else {
            order
        };
        // Equal rows keep one order, so they do not swap between samples.
        order.then_with(|| a.info.key.cmp(&b.info.key))
    }
}

/// One line of the table.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub process: Rc<Process>,
    /// Indentation in the tree view, `0` in the list.
    pub depth: u16,
    /// Whether the tree has processes below this one.
    pub children: bool,
    /// Whether those are shown.
    pub expanded: bool,
}

impl Row {
    pub(crate) fn key(&self) -> ProcessKey {
        self.process.info.key
    }
}

/// Whether a process matches the search text, which is already lowercase.
fn matches(process: &Process, query: &str) -> bool {
    let info = &process.info;
    info.name.to_lowercase().contains(query)
        || info.path.to_lowercase().contains(query)
        || info.user.to_lowercase().contains(query)
        || info.key.pid.to_string().contains(query)
}

/// Builds the visible rows.
///
/// The list keeps matching processes only. The tree also keeps the parents of
/// a match and ignores collapsed branches while searching, so every match is
/// visible.
pub(crate) fn build(
    processes: &[Rc<Process>],
    query: &str,
    sort: Sort,
    tree: bool,
    collapsed: &HashSet<ProcessKey>,
) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    if !tree {
        let mut found: Vec<&Rc<Process>> = processes
            .iter()
            .filter(|process| query.is_empty() || matches(process, &query))
            .collect();
        found.sort_by(|a, b| sort.compare(a, b));
        return found
            .into_iter()
            .map(|process| Row {
                process: Rc::clone(process),
                depth: 0,
                children: false,
                expanded: false,
            })
            .collect();
    }

    let by_pid: HashMap<u32, usize> = processes
        .iter()
        .enumerate()
        .map(|(index, process)| (process.info.key.pid, index))
        .collect();
    let parent_of = |index: usize| -> Option<usize> {
        let info = &processes[index].info;
        let parent = *by_pid.get(&info.parent)?;
        // A parent cannot be younger than its child. Windows keeps the parent
        // ID of a process that exited, and another one may have taken it.
        let older = match (processes[parent].info.started, info.started) {
            (Some(parent), Some(child)) => parent <= child,
            _ => true,
        };
        (parent != index && older).then_some(parent)
    };

    let mut visible = vec![query.is_empty(); processes.len()];
    if !query.is_empty() {
        for (index, process) in processes.iter().enumerate() {
            if !matches(process, &query) {
                continue;
            }
            let mut next = Some(index);
            while let Some(current) = next.filter(|&current| !visible[current]) {
                visible[current] = true;
                next = parent_of(current);
            }
        }
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); processes.len()];
    let mut roots = Vec::new();
    for index in (0..processes.len()).filter(|&index| visible[index]) {
        match parent_of(index) {
            Some(parent) => children[parent].push(index),
            None => roots.push(index),
        }
    }
    let order = |list: &mut Vec<usize>| {
        list.sort_by(|&a, &b| sort.compare(&processes[a], &processes[b]));
    };
    order(&mut roots);
    for list in &mut children {
        order(list);
    }

    let mut rows = Vec::new();
    let mut seen = vec![false; processes.len()];
    let walk = |start: usize, rows: &mut Vec<Row>, seen: &mut Vec<bool>| {
        let mut stack = vec![(start, 0_u16)];
        while let Some((index, depth)) = stack.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            let has_children = !children[index].is_empty();
            let expanded = has_children
                && (!query.is_empty() || !collapsed.contains(&processes[index].info.key));
            rows.push(Row {
                process: Rc::clone(&processes[index]),
                depth,
                children: has_children,
                expanded,
            });
            if expanded {
                let below = depth.saturating_add(1);
                stack.extend(children[index].iter().rev().map(|&child| (child, below)));
            } else {
                // Hidden rows count as placed, so they do not come back as
                // unreachable ones below.
                let mut hidden = children[index].clone();
                while let Some(child) = hidden.pop() {
                    if !std::mem::replace(&mut seen[child], true) {
                        hidden.extend_from_slice(&children[child]);
                    }
                }
            }
        }
    };
    for &root in &roots {
        walk(root, &mut rows, &mut seen);
    }
    // Processes that name each other as parents are reachable from no root.
    for index in 0..processes.len() {
        if visible[index] && !seen[index] {
            walk(index, &mut rows, &mut seen);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::ProcessInfo;

    fn process(pid: u32, parent: u32, name: &str, cpu: f32, memory: u64) -> Rc<Process> {
        Rc::new(Process {
            info: ProcessInfo {
                key: ProcessKey {
                    pid,
                    start: u64::from(pid),
                },
                parent,
                name: name.into(),
                user: String::from("alex"),
                memory,
                started: Some(u64::from(pid)),
                ..ProcessInfo::default()
            },
            cpu: Some(cpu),
        })
    }

    fn sample() -> Vec<Rc<Process>> {
        vec![
            process(1, 0, "init", 0.0, 10),
            process(10, 1, "Shell", 1.0, 30),
            process(11, 10, "build", 80.0, 500),
            process(12, 10, "editor", 5.0, 900),
            process(20, 1, "daemon", 2.0, 20),
        ]
    }

    fn pids(rows: &[Row]) -> Vec<u32> {
        rows.iter().map(|row| row.key().pid).collect()
    }

    fn list(query: &str, sort: Sort) -> Vec<u32> {
        pids(&build(&sample(), query, sort, false, &HashSet::new()))
    }

    #[test]
    fn a_header_press_picks_the_column_then_turns_it_around() {
        let sort = Sort::default();
        assert_eq!(list("", sort), [11, 12, 20, 10, 1]);
        assert_eq!(list("", sort.pressed(Column::Cpu)), [1, 10, 20, 12, 11]);
        assert_eq!(list("", sort.pressed(Column::Memory)), [12, 11, 10, 20, 1]);
        assert_eq!(list("", sort.pressed(Column::Name)), [11, 20, 12, 1, 10]);
        assert_eq!(list("", sort.pressed(Column::Pid)), [1, 10, 11, 12, 20]);
    }

    #[test]
    fn search_looks_at_name_user_and_pid() {
        assert_eq!(list("SHELL", Sort::default()), [10]);
        assert_eq!(list("12", Sort::default()), [12]);
        assert_eq!(list("alex", Sort::default()).len(), 5);
        assert!(list("nothing", Sort::default()).is_empty());
    }

    #[test]
    fn the_tree_indents_children_and_sorts_siblings() {
        let rows = build(&sample(), "", Sort::default(), true, &HashSet::new());
        assert_eq!(pids(&rows), [1, 20, 10, 11, 12]);
        let depths: Vec<u16> = rows.iter().map(|row| row.depth).collect();
        assert_eq!(depths, [0, 1, 1, 2, 2]);
        assert!(rows[0].children && rows[0].expanded);
        assert!(!rows[1].children);
    }

    #[test]
    fn a_collapsed_branch_hides_its_processes_until_a_search() {
        let collapsed = HashSet::from([ProcessKey { pid: 10, start: 10 }]);
        let rows = build(&sample(), "", Sort::default(), true, &collapsed);
        assert_eq!(pids(&rows), [1, 20, 10]);
        assert!(!rows[2].expanded && rows[2].children);
        let found = build(&sample(), "editor", Sort::default(), true, &collapsed);
        assert_eq!(pids(&found), [1, 10, 12]);
    }

    #[test]
    fn cycles_and_reused_parent_ids_lose_no_process() {
        // Without start times nothing tells which of 5 and 6 is the parent.
        let timeless = |pid, parent, name| {
            let mut process = process(pid, parent, name, 0.0, 0);
            Rc::make_mut(&mut process).info.started = None;
            process
        };
        let mut processes = vec![
            timeless(5, 6, "a"),
            timeless(6, 5, "b"),
            process(7, 7, "c", 0.0, 0),
        ];
        // Process 30 claims to be the parent of the older process 8.
        processes.push(process(30, 0, "young", 0.0, 0));
        processes.push(process(8, 30, "old", 0.0, 0));
        let rows = build(&processes, "", Sort::by(Column::Pid), true, &HashSet::new());
        let mut found = pids(&rows);
        found.sort_unstable();
        assert_eq!(found, [5, 6, 7, 8, 30]);
        assert_eq!(
            rows.iter()
                .find(|row| row.key().pid == 8)
                .map(|row| row.depth),
            Some(0)
        );
    }
}
