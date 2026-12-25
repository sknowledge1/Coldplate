use std::collections::HashMap;

use super::*;

struct Reading(Option<f64>, HashMap<u32, f64>);

impl World for Reading {
    fn value(&self, _: &str) -> Option<f64> {
        self.0
    }

    fn runs(&self, _: &str) -> bool {
        false
    }

    fn stored(&self, block: u32) -> Option<f64> {
        self.1.get(&block).copied()
    }

    fn store(&mut self, block: u32, value: f64) {
        self.1.insert(block, value);
    }
}

const ORDERS: [[u32; 3]; 6] = [
    [3, 4, 5],
    [3, 5, 4],
    [4, 3, 5],
    [4, 5, 3],
    [5, 3, 4],
    [5, 4, 3],
];

fn record([store, compare, round]: [u32; 3], kind: Kind, missing: Missing) -> Graph {
    let mut source = Kind::source("reading");
    if let Kind::Source { missing: set, .. } = &mut source {
        *set = missing;
    }
    let (digits, mode) = (1, Rounding::Nearest);
    let mut graph = Graph::empty();
    for (id, kind, inputs) in [
        (2, source, vec![]),
        (store, Kind::Storage, vec![Some(compare), None]),
        (compare, kind, vec![Some(2), Some(round)]),
        (round, Kind::Round { digits, mode }, vec![Some(store)]),
    ] {
        let mut block = Block::new(id, kind, 0.0, 0.0);
        for (port, from) in inputs.into_iter().enumerate() {
            block.set_input(
                port,
                from.map_or(Input::Fixed(1.0), |from| Input::From { from }),
            );
        }
        graph.blocks.push(block);
    }
    graph.blocks.sort_by_key(|block| block.id);
    graph.blocks[0].set_input(0, Input::From { from: store });
    graph
}

fn run(graph: &Graph, world: &mut Reading, readings: &[(usize, Option<f64>)]) -> Vec<Option<f64>> {
    let mut runner = Runner::new(graph);
    let mut seen = Vec::new();
    for (rounds, reading) in readings {
        world.0 = *reading;
        seen.extend((0..*rounds).map(|_| runner.step(graph, world)));
    }
    seen
}

#[test]
fn a_record_survives_a_restart_and_a_higher_value_passes_it_at_once() {
    for ids in ORDERS {
        let graph = record(ids, Kind::Larger, Missing::Fallback);
        let mut world = Reading(None, HashMap::from([(ids[0], 90.0)]));
        let seen = run(&graph, &mut world, &[(6, Some(30.0))]);
        assert_eq!(seen[1..], [Some(90.0); 5], "{ids:?}");
        assert_eq!(world.1[&ids[0]], 90.0);
        run(&graph, &mut world, &[(1, Some(95.0)), (5, Some(94.0))]);
        assert_eq!(world.1[&ids[0]], 95.0, "{ids:?}");
        let seen = run(&graph, &mut world, &[(6, None)]);
        assert_eq!(seen[2..], [Some(100.0); 4], "{ids:?}");
    }
}

#[test]
fn a_record_without_a_value_goes_on_when_its_source_returns() {
    for (kind, stored, best) in [
        (Kind::Larger, None, 40.0),
        (Kind::Larger, Some(90.0), 90.0),
        (Kind::Smaller, None, 30.0),
        (Kind::Smaller, Some(20.0), 20.0),
    ] {
        for ids in ORDERS {
            let graph = record(ids, kind.clone(), Missing::NoValue);
            let mut world = Reading(
                None,
                stored.map(|value| (ids[0], value)).into_iter().collect(),
            );
            let gap = [(4, None), (4, Some(30.0)), (30, None), (4, Some(40.0))];
            let seen = run(&graph, &mut world, &gap);
            assert_eq!(seen[1..4], [None; 3], "{ids:?} {seen:?}");
            assert_eq!(seen[20..38], [None; 18], "{ids:?} {seen:?}");
            assert_eq!(seen[41], Some(best), "{ids:?} {seen:?}");
            assert_eq!(world.1[&ids[0]], best);
        }
    }
}

#[test]
fn a_loop_that_limits_or_sets_its_memory_is_no_record() {
    let graph = record([3, 4, 5], Kind::Larger, Missing::NoValue);
    assert_eq!(records(&graph), [None, None, Some(2), Some(2), Some(2)]);
    let mut limited = graph.clone();
    limited.blocks[4].kind = Kind::Smaller;
    let mut set = graph;
    set.blocks[2].set_input(1, Input::From { from: 4 });
    for graph in [limited, set] {
        assert_eq!(records(&graph), [None; 5]);
    }
}

#[test]
fn a_fallback_before_the_first_reading_is_shown_but_not_stored() {
    for (stored, best) in [(None, 35.0), (Some(90.0), 90.0)] {
        for ids in ORDERS {
            let graph = record(ids, Kind::Larger, Missing::Fallback);
            let mut world = Reading(
                None,
                stored.map(|value| (ids[0], value)).into_iter().collect(),
            );
            let seen = run(
                &graph,
                &mut world,
                &[(6, None), (1, Some(35.0)), (6, Some(30.0))],
            );
            assert_eq!(seen[3..6], [Some(100.0); 3], "{ids:?} {seen:?}");
            assert_eq!(seen[10..], [Some(best); 3], "{ids:?} {seen:?}");
            assert_eq!(world.1[&ids[0]], best);
        }
    }
}

#[test]
fn a_shown_fallback_stays_while_s_is_off_until_the_first_reading() {
    for ids in ORDERS {
        for (kind, stored, best) in [
            (Kind::Storage, Some(31.0), 31.0),
            (Kind::Memory, None, 24.0),
        ] {
            let mut graph = record(ids, Kind::Larger, Missing::Fallback);
            let holder = graph.blocks.iter().position(|block| block.id == ids[0]);
            let holder = holder.unwrap();
            graph.blocks[holder].kind = kind;
            let mut off = graph.clone();
            off.blocks[holder].set_input(1, Input::Fixed(0.0));
            let on = if stored.is_some() { &graph } else { &off };
            let mut world = Reading(
                None,
                stored.map(|value| (ids[0], value)).into_iter().collect(),
            );
            let mut runner = Runner::new(on);
            let mut seen: Vec<_> = (0..4).map(|_| runner.step(on, &mut world)).collect();
            seen.extend((0..6).map(|_| runner.step(&off, &mut world)));
            assert_eq!(seen[3..], [Some(100.0); 7], "{ids:?} {seen:?}");
            world.0 = Some(24.0);
            let seen: Vec<_> = (0..6).map(|_| runner.step(&off, &mut world)).collect();
            assert_eq!(seen[3..], [Some(best); 3], "{ids:?} {seen:?}");
            assert_eq!(world.1.get(&ids[0]).copied(), stored);
        }
    }
}

#[test]
fn a_test_before_the_first_reading_is_kept_like_a_reading() {
    for ids in ORDERS {
        for missing in [Missing::Fallback, Missing::NoValue] {
            let mut graph = record(ids, Kind::Larger, missing);
            for block in &mut graph.blocks {
                if let Kind::Source {
                    test_value,
                    test_seconds,
                    ..
                } = &mut block.kind
                {
                    (*test_value, *test_seconds) = (42.0, 5);
                }
            }
            let mut world = Reading(None, HashMap::from([(ids[0], 31.0)]));
            let mut runner = Runner::new(&graph);
            for round in 0..20 {
                if round == 4 {
                    assert!(runner.test(&graph, 2));
                }
                world.0 = (round > 13).then_some(24.0);
                runner.step(&graph, &mut world);
            }
            assert_eq!(world.1[&ids[0]], 42.0, "{ids:?}");
        }
    }
}
