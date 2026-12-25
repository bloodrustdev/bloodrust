//! Lightweight native state-machine property-test runner.
//!
//! A [`StateMachine`] pairs a simple model with the real system. The runner
//! generates actions from a seeded RNG, applies each action to both sides and
//! checks the invariant after every step. Failures carry the seed, step index,
//! offending action and the full action history, so a failing run is replayed
//! deterministically by passing the same seed and step count.

use crate::oracle::SeededRng;
use core::fmt;

/// A model-based state machine under test.
///
/// The model is a simple, obviously correct state; the system is the real
/// implementation. Implementors generate actions deterministically from the
/// supplied RNG, apply them to both sides and check that they still agree.
pub trait StateMachine {
    /// An input action applied to both model and system.
    type Action: Clone + fmt::Debug;
    /// Simple reference state, created with `Default`.
    type Model: Default;
    /// Real implementation state, created with `Default`.
    type System: Default;

    /// Generates the next action from `rng`.
    fn gen_action(&mut self, rng: &mut SeededRng) -> Self::Action;

    /// Applies `action` to the reference model.
    fn apply_model(&mut self, model: &mut Self::Model, action: &Self::Action);

    /// Applies `action` to the real system.
    fn apply_system(&mut self, system: &mut Self::System, action: &Self::Action);

    /// Checks the invariant linking `model` and `system`.
    ///
    /// Returning `Err(message)` fails the run at the current step.
    fn check_invariant(&mut self, model: &Self::Model, system: &Self::System) -> Result<(), String>;
}

/// Details of a failed state-machine run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateMachineFailure<A> {
    /// Seed that produced the failing run; pass it to
    /// [`run_state_machine`] again to replay.
    pub seed: u64,
    /// Zero-based step at which the invariant failed.
    pub step: u64,
    /// Action applied at the failing step.
    pub action: A,
    /// Invariant failure message returned by the state machine.
    pub message: String,
    /// Actions applied up to and including the failing step.
    pub history: Vec<A>,
}

impl<A: fmt::Debug> fmt::Display for StateMachineFailure<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "state machine invariant failed at seed={} step={}: action={:?}: {}\nreplay with run_state_machine(seed={}, steps={})",
            self.seed,
            self.step,
            self.action,
            self.message,
            self.seed,
            self.step + 1
        )?;
        write!(f, "\nhistory: {:?}", self.history)
    }
}

impl<A: fmt::Debug> std::error::Error for StateMachineFailure<A> {}

/// Runs a state-machine property test for `steps` actions with `seed`.
///
/// The model and system start from `Default::default()`. After each action the
/// invariant is checked. On failure the full failure record is returned; the
/// same `seed` and at least `failure.step + 1` steps will replay the same
/// action sequence and fail at the same step.
///
/// # Example
///
/// ```
/// use bloodrust::oracle::SeededRng;
/// use bloodrust::state_machine::{run_state_machine, StateMachine};
///
/// #[derive(Debug, Clone)]
/// enum Op {
///     Add(u8),
///     Sub(u8),
/// }
///
/// struct Counter;
///
/// impl StateMachine for Counter {
///     type Action = Op;
///     type Model = u16;
///     type System = u16;
///
///     fn gen_action(&mut self, rng: &mut SeededRng) -> Op {
///         let amount = rng.below(10) as u8;
///         if rng.next_bool() { Op::Add(amount) } else { Op::Sub(amount) }
///     }
///     fn apply_model(&mut self, model: &mut u16, action: &Op) {
///         *model = match action {
///             Op::Add(n) => model.saturating_add(*n as u16),
///             Op::Sub(n) => model.saturating_sub(*n as u16),
///         };
///     }
///     fn apply_system(&mut self, system: &mut u16, action: &Op) {
///         *system = match action {
///             Op::Add(n) => system.saturating_add(*n as u16),
///             Op::Sub(n) => system.saturating_sub(*n as u16),
///         };
///     }
///     fn check_invariant(&mut self, model: &u16, system: &u16) -> Result<(), String> {
///         if model == system { Ok(()) } else { Err(format!("model {model} != system {system}")) }
///     }
/// }
///
/// let mut sm = Counter;
/// assert!(run_state_machine(&mut sm, 42, 500).is_ok());
/// ```
pub fn run_state_machine<S>(sm: &mut S, seed: u64, steps: u64) -> Result<(), StateMachineFailure<S::Action>>
where
    S: StateMachine,
{
    let mut rng = SeededRng::new(seed);
    let mut model = S::Model::default();
    let mut system = S::System::default();
    let mut history = Vec::new();
    let mut step = 0;
    while step < steps {
        let action = sm.gen_action(&mut rng);
        history.push(action.clone());
        sm.apply_model(&mut model, &action);
        sm.apply_system(&mut system, &action);
        if let Err(message) = sm.check_invariant(&model, &system) {
            return Err(StateMachineFailure {
                seed,
                step,
                action,
                message,
                history,
            });
        }
        step += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Op {
        Push(u8),
        Pop,
    }

    /// A model-based stack where the "optimized" system silently drops 7s when
    /// `buggy` is true. The model is a plain `Vec<u8>`.
    struct StackMachine {
        buggy: bool,
    }

    #[derive(Default)]
    struct StackModel(Vec<u8>);

    #[derive(Default)]
    struct StackSystem {
        data: Vec<u8>,
    }

    impl StateMachine for StackMachine {
        type Action = Op;
        type Model = StackModel;
        type System = StackSystem;

        fn gen_action(&mut self, rng: &mut SeededRng) -> Op {
            if rng.next_bool() {
                Op::Push(rng.below(16) as u8)
            } else {
                Op::Pop
            }
        }

        fn apply_model(&mut self, model: &mut StackModel, action: &Op) {
            match action {
                Op::Push(v) => model.0.push(*v),
                Op::Pop => {
                    model.0.pop();
                }
            }
        }

        fn apply_system(&mut self, system: &mut StackSystem, action: &Op) {
            match action {
                Op::Push(v) => {
                    if self.buggy && *v == 7 {
                        return;
                    }
                    system.data.push(*v);
                }
                Op::Pop => {
                    system.data.pop();
                }
            }
        }

        fn check_invariant(&mut self, model: &StackModel, system: &StackSystem) -> Result<(), String> {
            if model.0 == system.data {
                Ok(())
            } else {
                Err(format!("model {:?} != system {:?}", model.0, system.data))
            }
        }
    }

    #[test]
    fn passing_machine_completes_all_steps() {
        let mut sm = StackMachine { buggy: false };
        assert_eq!(run_state_machine(&mut sm, 1234, 2_000), Ok(()));
    }

    #[test]
    fn zero_steps_is_ok() {
        let mut sm = StackMachine { buggy: true };
        assert_eq!(run_state_machine(&mut sm, 99, 0), Ok(()));
    }

    #[test]
    fn buggy_machine_reports_seed_step_action_and_history() {
        let mut sm = StackMachine { buggy: true };
        let failure = run_state_machine(&mut sm, 777, 500).unwrap_err();
        assert_eq!(failure.seed, 777);
        assert_eq!(failure.action, Op::Push(7));
        assert_eq!(failure.history.len() as u64, failure.step + 1);
        assert_eq!(failure.history.last(), Some(&Op::Push(7)));
        assert!(failure.message.contains("model"), "{}", failure.message);
        let text = failure.to_string();
        assert!(text.contains("seed=777"), "{text}");
        assert!(text.contains(&format!("step={}", failure.step)), "{text}");
        assert!(text.contains("Push(7)"), "{text}");
        assert!(text.contains("replay with run_state_machine(seed=777"), "{text}");
        assert!(text.contains("history:"), "{text}");
    }

    #[test]
    fn failing_run_replays_identically_from_seed() {
        let mut first = StackMachine { buggy: true };
        let a = run_state_machine(&mut first, 4242, 100).unwrap_err();
        let mut second = StackMachine { buggy: true };
        let b = run_state_machine(&mut second, 4242, 100).unwrap_err();
        assert_eq!(a, b);
        assert_eq!(a.history, b.history);

        // A different seed produces a different action stream.
        let mut other = StackMachine { buggy: true };
        let c = run_state_machine(&mut other, 4243, 100).unwrap_err();
        assert_ne!(a.history, c.history);
    }

    #[test]
    fn failure_is_usable_as_std_error() {
        let mut sm = StackMachine { buggy: true };
        let failure = run_state_machine(&mut sm, 777, 500).unwrap_err();
        let boxed: Box<dyn std::error::Error> = Box::new(failure);
        assert!(boxed.to_string().contains("seed=777"));
    }

    #[test]
    fn zero_seed_is_replayable() {
        let mut a = StackMachine { buggy: true };
        let first = run_state_machine(&mut a, 0, 500).unwrap_err();
        let mut b = StackMachine { buggy: true };
        let second = run_state_machine(&mut b, 0, 500).unwrap_err();
        assert_eq!(first, second);
    }
}
