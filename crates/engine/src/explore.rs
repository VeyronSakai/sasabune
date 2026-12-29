use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use serde::Serialize;

use crate::assets::Assets;
use crate::diagnostic::Diagnostic;
use crate::sim::{Game, Simulation};
use crate::world::StateHash;

/// 調べた結果。
#[derive(Debug)]
pub struct Exploration<I> {
    /// すべての状態を調べきったか。`false` のとき、`findings` が空でも問題がないとは言えない。
    pub complete: bool,
    pub states: usize,
    /// 種類ごとに 1 件。同じ種類が複数あれば、操作の回数が最も少ないものを選ぶ。
    pub findings: Vec<Finding<I>>,
}

#[derive(Debug)]
pub struct Finding<I> {
    pub kind: FindingKind,
    /// 開始から、問題の状態になるまでの操作。
    pub inputs: Vec<I>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum FindingKind {
    /// 不変条件が破れた。
    Invariant { name: &'static str },
    /// この状態から、どう操作してもクリアできない。
    Stuck,
    /// `RECORD_ONLY` の値か経過した回数が、ルールに影響している。
    /// 同じとみなした状態から違う結果が出たので、ほかの結果も信用できない。
    RecordAffectsRules,
}

impl fmt::Display for FindingKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Invariant { name } => write!(f, "不変条件 `{name}` が破れました"),
            Self::Stuck => f.write_str("ここからは、どう操作してもクリアできません"),
            Self::RecordAffectsRules => f.write_str(
                "RECORD_ONLY の値か経過した回数によって、次の状態が変わりました。\
                 影響する値から RECORD_ONLY を外してください",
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
    /// 直前の状態と、選んだ操作の番号。
    from: Option<(usize, usize)>,
    cleared: bool,
    /// 操作ごとの次の状態。まだ調べていなければ空。
    next: Vec<usize>,
}

/// 開始の状態から起こりうる状態を、操作の少ない順に `limit` 個まで調べる。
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
    // 同じとみなしたが、記録や経過した回数の違う状態。状態ごとに 1 つだけ比べる。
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

/// クリアにも、まだ調べていない状態にもたどり着けない、最初の状態。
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
