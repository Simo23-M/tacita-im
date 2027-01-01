//! A call to someone with several devices rings on all of them, and is one call: this keeps
//! together its legs, one for each device. The first that answers or declines decides.
//!
//! Each leg has its own room and key, so for the relay and for the devices it is a call
//! like any other. See ADR 0039.

use crate::call::{Ending, Event, Phase, State};

/// What to do with the legs that have not been answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Rest {
    Continue,
    /// All of them except this one: the person has decided there.
    Stop(usize),
}

/// The legs of a call, seen as one.
pub struct Fork {
    legs: Vec<Leg>,
    /// The one that was answered.
    chosen: Option<usize>,
    joined: bool,
    ended: bool,
    /// The last state that was told, before an answer.
    told: State,
}

#[derive(Clone, Copy)]
struct Leg {
    state: State,
    joined: bool,
}

impl Leg {
    fn ending(&self) -> Option<Ending> {
        match self.state.phase {
            Phase::Ended(ending) => Some(ending),
            _ => None,
        }
    }
}

impl Fork {
    pub fn new(legs: usize) -> Self {
        let state = State::new(Phase::Reaching);
        Self {
            legs: vec![
                Leg {
                    state,
                    joined: false,
                };
                legs
            ],
            chosen: None,
            joined: false,
            ended: false,
            told: state,
        }
    }

    /// Something has happened on a leg. Returns what has happened to the call, if anything.
    pub fn hear(&mut self, leg: usize, event: Event) -> (Option<Event>, Rest) {
        if self.ended || self.chosen.is_some_and(|chosen| chosen != leg) {
            return (None, Rest::Continue);
        }
        match event {
            Event::Joined => {
                self.legs[leg].joined = true;
                (self.all_there(), Rest::Continue)
            }
            Event::Phase(state) => self.changed(leg, state),
            event @ (Event::Voice(..) | Event::Picture(_) | Event::Failed(_)) => {
                (Some(event), Rest::Continue)
            }
        }
    }

    /// The devices are told all together, and would give up on a room with nobody inside.
    fn all_there(&mut self) -> Option<Event> {
        let settled = |leg: &Leg| leg.joined || leg.ending().is_some();
        let some = self.legs.iter().any(|leg| leg.joined);
        let now = !self.joined && some && self.legs.iter().all(settled);
        self.joined |= now;
        now.then_some(Event::Joined)
    }

    fn changed(&mut self, leg: usize, state: State) -> (Option<Event>, Rest) {
        self.legs[leg].state = state;
        match state.phase {
            Phase::Talking => {
                let rest = match self.chosen.replace(leg) {
                    None => Rest::Stop(leg),
                    Some(_) => Rest::Continue,
                };
                (Some(Event::Phase(state)), rest)
            }
            // This side has left the call for another one, and nobody needs to know.
            Phase::Ended(Ending::Elsewhere) if self.legs.len() > 1 => (None, Rest::Continue),
            Phase::Ended(ending) if self.chosen.is_some() || ending == Ending::Declined => {
                self.ended = true;
                (Some(Event::Phase(state)), Rest::Stop(leg))
            }
            Phase::Ended(_) if self.legs.iter().all(|leg| leg.ending().is_some()) => {
                self.ended = true;
                // Being busy says more than not answering.
                let busy = self.legs.iter().map(|leg| leg.state);
                let busy = busy
                    .into_iter()
                    .find(|it| it.phase == Phase::Ended(Ending::Busy));
                (Some(Event::Phase(busy.unwrap_or(state))), Rest::Continue)
            }
            // The others may have been waiting only for this one.
            Phase::Ended(_) => (self.all_there(), Rest::Continue),
            Phase::Reaching | Phase::Ringing => {
                let rings = |leg: &&Leg| leg.state.phase == Phase::Ringing;
                let state = self.legs.iter().find(rings).map_or(state, |leg| leg.state);
                let changed = std::mem::replace(&mut self.told, state) != state;
                (changed.then_some(Event::Phase(state)), Rest::Continue)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a call with `legs` devices does, given what happens on each.
    struct Trial(Fork);

    impl Trial {
        fn joined(legs: usize) -> Self {
            let mut fork = Fork::new(legs);
            for leg in 0..legs {
                let (event, _) = fork.hear(leg, Event::Joined);
                assert_eq!(matches!(event, Some(Event::Joined)), leg + 1 == legs);
            }
            Self(fork)
        }

        fn hear(&mut self, leg: usize, phase: Phase) -> (Option<Phase>, Rest) {
            let (event, rest) = self.0.hear(leg, Event::Phase(State::new(phase)));
            let phase = event.map(|event| match event {
                Event::Phase(state) => state.phase,
                _ => panic!("something else"),
            });
            (phase, rest)
        }

        fn is_deaf(&mut self, leg: usize) -> bool {
            self.0.hear(leg, Event::Voice(1, vec![])).0.is_none()
        }
    }

    #[test]
    fn with_one_device_everything_passes() {
        let phases = [
            Phase::Ringing,
            Phase::Talking,
            Phase::Talking,
            Phase::Ended(Ending::HungUp),
        ];
        let mut trial = Trial::joined(1);
        for phase in phases {
            assert_eq!(trial.hear(0, phase).0, Some(phase));
        }
        for ending in [
            Ending::Unanswered,
            Ending::Busy,
            Ending::Failed,
            Ending::Elsewhere,
        ] {
            let ended = Phase::Ended(ending);
            assert_eq!(Trial::joined(1).hear(0, ended).0, Some(ended));
        }
    }

    #[test]
    fn the_first_to_answer_takes_the_call() {
        let mut trial = Trial::joined(3);
        assert_eq!(trial.hear(1, Phase::Ringing).0, Some(Phase::Ringing));
        // It was ringing already.
        assert_eq!(trial.hear(0, Phase::Ringing).0, None);
        let answered = (Some(Phase::Talking), Rest::Stop(0));
        assert_eq!(trial.hear(0, Phase::Talking), answered);
        // Too late.
        assert_eq!(trial.hear(1, Phase::Talking), (None, Rest::Continue));
        assert_eq!(trial.hear(2, Phase::Ended(Ending::Busy)).0, None);
        assert!(trial.is_deaf(1) && !trial.is_deaf(0));
        let ended = Phase::Ended(Ending::HungUp);
        assert_eq!(trial.hear(1, ended).0, None);
        assert_eq!(trial.hear(0, ended).0, Some(ended));
        assert!(trial.is_deaf(0));
    }

    #[test]
    fn who_declines_does_it_for_all() {
        let mut trial = Trial::joined(2);
        trial.hear(0, Phase::Ringing);
        trial.hear(1, Phase::Ringing);
        let declined = Phase::Ended(Ending::Declined);
        assert_eq!(trial.hear(1, declined), (Some(declined), Rest::Stop(1)));
        assert_eq!(trial.hear(0, Phase::Talking).0, None);
    }

    #[test]
    fn it_goes_on_while_one_can_still_answer() {
        let busy = Phase::Ended(Ending::Busy);
        let unanswered = Phase::Ended(Ending::Unanswered);
        let mut trial = Trial::joined(3);
        assert_eq!(trial.hear(0, busy), (None, Rest::Continue));
        assert_eq!(trial.hear(1, Phase::Ringing).0, Some(Phase::Ringing));
        assert_eq!(trial.hear(1, unanswered).0, None);
        assert_eq!(trial.hear(2, unanswered).0, Some(busy));
        // Leaving for another call is a secret.
        let elsewhere = Phase::Ended(Ending::Elsewhere);
        let mut trial = Trial::joined(2);
        assert_eq!(trial.hear(0, elsewhere).0, None);
        assert_eq!(trial.hear(1, elsewhere).0, None);
    }

    #[test]
    fn a_leg_that_fails_does_not_keep_the_others_waiting() {
        let mut fork = Fork::new(2);
        assert!(fork.hear(1, Event::Joined).0.is_none());
        let failed = Event::Phase(State::new(Phase::Ended(Ending::Failed)));
        assert!(matches!(fork.hear(0, failed).0, Some(Event::Joined)));
        assert!(fork.hear(1, Event::Joined).0.is_none());
    }
}
