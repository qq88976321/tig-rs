// Copyright (c) 2026 qq88976321
//
// This program is free software; you can redistribute it and/or
// modify it under the terms of the GNU General Public License as
// published by the Free Software Foundation; either version 2 of
// the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! The commits reachable from one tip in the order of `git log --topo-order`.

use std::collections::{BinaryHeap, HashMap};
use std::sync::{Condvar, Mutex};

use gix_commitgraph::{Graph, Position};
use gix_hash::ObjectId;

use super::commit::parse_parents;
use super::commit_graph::{generation, IndexFiles};
use super::objects::Objects;
use super::repository::Repository;
use super::Error;

/// The commits reachable from one tip.  They have numbers: those in the commit-graph their
/// position there, all others (every one, if there is no commit-graph) the numbers after that.
pub struct History {
    graph: Option<Graph>,
    graph_len: u32,
    has_corrected_dates: bool,
    /// The commits that are not in the commit-graph; the first one is the tip, if any.
    other_ids: Vec<ObjectId>,
    /// The parents of the other commit `n` are `other_parents[starts[n]..starts[n + 1]]`.
    starts: Vec<u32>,
    other_parents: Vec<u32>,
    tip: u32,
    /// The contents of the first commits that were read, to not read them again.
    pub first_data: Data,
}

/// Not in the commit-graph: newer than everything in it.
const NOT_IN_GRAPH: u64 = u64::MAX;

impl History {
    pub fn load(repository: &Repository, files: &IndexFiles, objects: &Objects, jobs: usize) -> Result<History, Error> {
        let head = repository.tip;
        let graph = files.open_commit_graph()?;
        let has_corrected_dates = graph.as_ref().is_some_and(Graph::corrected_commit_dates_available);
        let graph_len = graph.as_ref().map_or(0, Graph::num_commits);

        if let Some(tip) = graph.as_ref().and_then(|graph| graph.lookup(head)) {
            return Ok(History { graph, graph_len, has_corrected_dates, other_ids: Vec::new(), starts: vec![0], other_parents: Vec::new(), tip: tip.0, first_data: Data::default() });
        }
        let (other_ids, parents, first_data) = read_parents(objects, head, graph.as_ref(), jobs)?;
        let mut history = History { graph, graph_len, has_corrected_dates, other_ids, starts: vec![0], other_parents: Vec::new(), tip: graph_len, first_data };
        for parents in parents {
            history.other_parents.extend(parents);
            history.starts.push(history.other_parents.len() as u32);
        }
        Ok(history)
    }

    pub fn has_commit_graph(&self) -> bool {
        self.graph.is_some()
    }

    fn len(&self) -> usize {
        self.graph_len as usize + self.other_ids.len()
    }

    pub fn id(&self, commit: u32) -> ObjectId {
        match &self.graph {
            Some(graph) if commit < self.graph_len => graph.id_at(Position(commit)).to_owned(),
            _ => self.other_ids[(commit - self.graph_len) as usize],
        }
    }

    pub fn tip_id(&self) -> ObjectId {
        self.id(self.tip)
    }

    fn generation(&self, commit: u32) -> Result<u64, Error> {
        match &self.graph {
            Some(graph) if commit < self.graph_len => generation(&graph.commit_at(Position(commit)), self.has_corrected_dates),
            _ => Ok(NOT_IN_GRAPH),
        }
    }

    /// Otherwise commits would be missing or in the wrong order.
    fn check_generations(&self, child: u64, parent: u64) -> Result<(), Error> {
        if child != NOT_IN_GRAPH && parent >= child {
            return Err("the commit-graph is damaged".into());
        }
        Ok(())
    }

    /// Whether these are the parents of the commit according to the commit-graph, too.
    pub fn has_parents(&self, commit: u32, ids: &[ObjectId]) -> Result<bool, Error> {
        let mut parents = Vec::new();
        self.parents(commit, &mut parents)?;
        Ok(parents.iter().map(|&parent| self.id(parent)).eq(ids.iter().copied()))
    }

    fn parents(&self, commit: u32, parents: &mut Vec<u32>) -> Result<(), Error> {
        parents.clear();
        match &self.graph {
            Some(graph) if commit < self.graph_len => {
                for parent in graph.commit_at(Position(commit)).iter_parents() {
                    parents.push(parent.map_err(|error| error.to_string())?.0);
                }
            }
            _ => {
                let index = (commit - self.graph_len) as usize;
                parents.extend_from_slice(&self.other_parents[self.starts[index] as usize..self.starts[index + 1] as usize]);
            }
        }
        Ok(())
    }

    /// git's `--topo-order` for a single tip: a commit follows its last child, and the last
    /// parent of a merge comes first.  `emit` gets the commits as soon as their place is
    /// certain, and returns false to stop.
    ///
    /// A parent has a lower generation than its children.  So all children of a commit have
    /// been counted once every commit of a higher generation has been looked at, and there is
    /// no need to wait for the rest of the history.
    pub fn for_each_in_topological_order(&self, mut emit: impl FnMut(u32) -> bool) -> Result<(), Error> {
        let mut children = vec![0u32; self.len()];
        /* Commits that are known, but whose parents have not been counted yet. */
        let mut uncounted = BinaryHeap::from([(self.generation(self.tip)?, self.tip)]);
        let mut seen = vec![false; self.len()];
        let mut stack = vec![self.tip];
        let (mut parents, mut counted) = (Vec::new(), Vec::new());

        seen[self.tip as usize] = true;
        while let Some(commit) = stack.pop() {
            if !emit(commit) {
                break;
            }
            self.parents(commit, &mut parents)?;
            let generation = self.generation(commit)?;
            let mut lowest = NOT_IN_GRAPH;
            for &parent in &parents {
                lowest = lowest.min(self.generation(parent)?);
                self.check_generations(generation, self.generation(parent)?)?;
            }

            while !parents.is_empty() && uncounted.peek().is_some_and(|&(generation, _)| generation > lowest || generation == NOT_IN_GRAPH) {
                let (_, child) = uncounted.pop().unwrap();
                self.parents(child, &mut counted)?;
                let child_generation = self.generation(child)?;
                for &parent in &counted {
                    self.check_generations(child_generation, self.generation(parent)?)?;
                    children[parent as usize] += 1;
                    if !std::mem::replace(&mut seen[parent as usize], true) {
                        uncounted.push((self.generation(parent)?, parent));
                    }
                }
            }
            for &parent in &parents {
                let count = &mut children[parent as usize];
                *count -= 1;
                if *count == 0 {
                    stack.push(parent);
                }
            }
        }
        Ok(())
    }
}

pub type Data = HashMap<ObjectId, Vec<u8>, gix_hashtable::hash::Builder>;

#[derive(Default)]
struct Walk {
    ids: Vec<ObjectId>,
    numbers: HashMap<ObjectId, u32, gix_hashtable::hash::Builder>,
    parents: Vec<Vec<u32>>,
    /// Commits before this number have been handed out.
    taken: usize,
    busy: usize,
    failed: Option<Error>,
    first_data: Data,
}

/// Read all commits that are not in the commit-graph, in parallel, for the numbers of their parents.
fn read_parents(
    objects: &Objects,
    head: ObjectId,
    graph: Option<&Graph>,
    jobs: usize,
) -> Result<(Vec<ObjectId>, Vec<Vec<u32>>, Data), Error> {
    let graph_len = graph.map_or(0, Graph::num_commits);
    const BATCH: usize = 64;
    const ALONE: usize = 1000;
    /* With less to do, it takes longer to wake another thread than to do it. */
    const WORTH_A_THREAD: usize = 16;
    let mut walk = Walk { ids: vec![head], parents: vec![Vec::new()], ..Walk::default() };
    walk.numbers.insert(head, graph_len);
    let (walk, changed) = (Mutex::new(walk), Condvar::new());

    let read_until = |objects: &Objects, limit: usize| {
        let mut state = walk.lock().unwrap();
        loop {
            while state.ids.len() - state.taken < WORTH_A_THREAD && state.busy > 0 && state.failed.is_none() {
                state = changed.wait(state).unwrap();
            }
            if state.taken == state.ids.len() || state.failed.is_some() || state.taken >= limit {
                changed.notify_all();
                return;
            }
            let first = state.taken;
            let batch: Vec<ObjectId> = state.ids[first..(first + BATCH).min(state.ids.len())].to_vec();
            state.taken += batch.len();
            state.busy += 1;
            drop(state);

            let read: Result<Vec<_>, Error> = batch.iter().map(|&id| {
                let data = objects.read_commit(id)?;
                Ok((parse_parents(&data)?, data))
            }).collect();

            state = walk.lock().unwrap();
            state.busy -= 1;
            match read {
                Ok(read) => {
                    for (offset, (parents, data)) in read.into_iter().enumerate() {
                        if limit == ALONE {
                            state.first_data.insert(batch[offset], data);
                        }
                        let numbers = parents.into_iter().map(|parent| {
                            if let Some(position) = graph.and_then(|graph| graph.lookup(parent)) {
                                return position.0;
                            }
                            let next = graph_len + state.ids.len() as u32;
                            let number = *state.numbers.entry(parent).or_insert(next);
                            if number == next {
                                state.ids.push(parent);
                                state.parents.push(Vec::new());
                            }
                            number
                        }).collect();
                        state.parents[first + offset] = numbers;
                    }
                }
                Err(error) => state.failed = Some(error),
            }
            if state.ids.len() - state.taken >= WORTH_A_THREAD || state.failed.is_some() {
                changed.notify_all();
            }
        }
    };

    /* Threads would only wait for each other in a small history. */
    read_until(objects, ALONE);
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            let objects = objects.clone();
            let read_until = &read_until;
            scope.spawn(move || read_until(&objects, usize::MAX));
        }
    });

    let walk = walk.into_inner().unwrap();
    match walk.failed {
        Some(error) => Err(error),
        None => Ok((walk.ids, walk.parents, walk.first_data)),
    }
}
