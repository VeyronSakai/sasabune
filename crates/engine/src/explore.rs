use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use serde::Serialize;

use crate::assets::Assets;
use crate::diagnostic::Diagnostic;
use crate::sim::{Game, Simulation};
use crate::world::StateHash;

/// The result of an exploration.
#[derive(Debug)]
pub struct Exploration<I> {
    /// Whether every state was explored. If `false`, empty `findings` do not mean there are no
    /// problems.
    pub complete: bool,
    pub states: usize,
    /// One per kind. If there are several of the same kind, the one with the fewest actions is
    /// chosen.
    pub findings: Vec<Finding<I>>,
}

#[derive(Debug)]
pub struct Finding<I> {
    pub kind: FindingKind,
    /// The actions from the start to the problematic state.
    pub inputs: Vec<I>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FindingKind {
    /// An invariant was broken.
    Invariant { name: &'static str },
    /// From this state, no sequence of actions can clear the game.
    Stuck,
    /// A `RECORD_ONLY` value or the number of elapsed ticks affects the rules. States considered
    /// the same gave different results, so the other results cannot be trusted either.
    RecordAffectsRules,
}

impl fmt::Display for FindingKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Invariant { name } => write!(f, "the invariant `{name}` was broken"),
            Self::Stuck => f.write_str("the game cannot be cleared from here, whatever the input"),
            Self::RecordAffectsRules => f.write_str(
                "a RECORD_ONLY value or the tick count changed the next state. \
                 Remove RECORD_ONLY from the values that affect it",
            ),
        }
    }
}

#[derive(Debug)]
pub enum ExploreError {
    Scene(Vec<Diagnostic>),
    NoRules,
}

struct State {
    /// The previous state and the number of the action chosen.
    from: Option<(usize, usize)>,
    cleared: bool,
    /// The next state for each action. Empty if not explored yet.
    next: Vec<usize>,
}

/// Explores up to `limit` states reachable from the starting state, in order of fewest actions.
pub fn explore<G: Game>(
    assets: &Assets,
    scene: &str,
    seed: u64,
    limit: usize,
) -> Result<Exploration<G::Input>, ExploreError> {
    let rules = G::rules().ok_or(ExploreError::NoRules)?;
    let start = Simulation::<G>::start(assets, scene, seed).map_err(ExploreError::Scene)?;
    let is_cleared = |simulation: &Simulation<G>| {
        rules.cleared.is_some_and(|cleared| cleared(simulation.world()))
    };

    let mut states = Vec::new();
    let mut seen: BTreeMap<StateHash, usize> = BTreeMap::new();
    let mut queue = VecDeque::new();
    // States considered the same but with different records or elapsed ticks. Only one is compared
    // per state.
    let mut twins = VecDeque::new();
    let mut has_twin = BTreeSet::new();
    let mut found: Vec<(FindingKind, usize)> = Vec::new();
    let mut complete = true;

    let broken = |simulation: &Simulation<G>, state: usize, found: &mut Vec<_>| {
        for invariant in &rules.invariants {
            let kind = FindingKind::Invariant { name: invariant.name };
            if !(invariant.holds)(simulation.world())
                && !found.iter().any(|(known, _)| *known == kind)
            {
                found.push((kind, state));
            }
        }
    };

    seen.insert(start.world().rule_hash(), 0);
    states.push(State { from: None, cleared: is_cleared(&start), next: Vec::new() });
    broken(&start, 0, &mut found);
    queue.push_back((0, start));

    while let Some((current, simulation)) = queue.pop_front() {
        let mut next = Vec::with_capacity(rules.inputs.len());
        for (choice, input) in rules.inputs.iter().enumerate() {
            let mut after = simulation.clone();
            after.step(input);
            let key = after.world().rule_hash();
            if let Some(&known) = seen.get(&key) {
                next.push(known);
                if has_twin.insert(known) {
                    twins.push_back((known, after));
                }
                continue;
            }
            if states.len() >= limit {
                complete = false;
                break;
            }
            let index = states.len();
            seen.insert(key, index);
            let cleared = is_cleared(&after);
            states.push(State { from: Some((current, choice)), cleared, next: Vec::new() });
            broken(&after, index, &mut found);
            next.push(index);
            queue.push_back((index, after));
        }
        if !complete {
            break;
        }
        states[current].next = next;
    }
    drop(queue);

    for (state, twin) in twins {
        let expected = &states[state].next;
        let differs = rules.inputs.iter().zip(expected).any(|(input, expected)| {
            let mut after = twin.clone();
            after.step(input);
            seen.get(&after.world().rule_hash()) != Some(expected)
        });
        if differs {
            found.push((FindingKind::RecordAffectsRules, state));
            break;
        }
    }

    if rules.cleared.is_some()
        && let Some(stuck) = first_stuck(&states)
    {
        found.push((FindingKind::Stuck, stuck));
    }

    let findings = found
        .into_iter()
        .map(|(kind, state)| Finding {
            kind,
            inputs: path(&states, state).into_iter().map(|i| rules.inputs[i].clone()).collect(),
        })
        .collect();
    Ok(Exploration { complete, states: states.len(), findings })
}

/// The first state that can reach neither a cleared state nor an unexplored one.
fn first_stuck(states: &[State]) -> Option<usize> {
    let mut before = vec![Vec::new(); states.len()];
    for (index, state) in states.iter().enumerate() {
        for &next in &state.next {
            before[next].push(index);
        }
    }
    let mut hopeful: Vec<bool> =
        states.iter().map(|state| state.cleared || state.next.is_empty()).collect();
    let mut stack: Vec<usize> = (0..states.len()).filter(|&index| hopeful[index]).collect();
    while let Some(index) = stack.pop() {
        for &previous in &before[index] {
            if !std::mem::replace(&mut hopeful[previous], true) {
                stack.push(previous);
            }
        }
    }
    hopeful.iter().position(|hopeful| !hopeful)
}

fn path(states: &[State], mut state: usize) -> Vec<usize> {
    let mut choices = Vec::new();
    while let Some((previous, choice)) = states[state].from {
        choices.push(choice);
        state = previous;
    }
    choices.reverse();
    choices
}
