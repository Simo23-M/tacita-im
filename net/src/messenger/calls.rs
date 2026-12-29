//! Which call this device is in, and what the history keeps of it. See ADR 0028.

use tacita_core::group_call::Tag;

use super::*;
use crate::group_call::GroupCall;
use crate::video::Order;

/// A call of either kind.
#[derive(Clone)]
pub enum AnyCall {
    Pair(Call),
    Group(GroupCall),
}

impl AnyCall {
    pub fn answer(&self) {
        match self {
            Self::Pair(call) => call.answer(),
            Self::Group(call) => call.answer(),
        }
    }

    /// Ends the call, or leaves it if it is of a group.
    pub fn hang_up(&self) {
        match self {
            Self::Pair(call) => call.hang_up(),
            Self::Group(call) => call.hang_up(),
        }
    }

    pub(super) fn leave(&self) {
        match self {
            Self::Pair(call) => call.leave(),
            Self::Group(call) => call.leave(),
        }
    }

    /// Sends a piece of sound.
    pub fn speak(&self, voice: Vec<u8>) {
        match self {
            Self::Pair(call) => call.speak(voice),
            Self::Group(call) => call.speak(voice),
        }
    }

    /// See [`Call::next_picture`].
    pub fn next_picture(&self) -> Option<Order> {
        match self {
            Self::Pair(call) => call.next_picture(),
            Self::Group(call) => call.next_picture(),
        }
    }

    /// Sends a picture in VP8.
    pub fn show(&self, picture: Vec<u8>) {
        match self {
            Self::Pair(call) => call.show(picture),
            Self::Group(call) => call.show(picture),
        }
    }

    pub(super) fn film(&self, on: bool) {
        match self {
            Self::Pair(call) => call.film(on),
            Self::Group(call) => call.film(on),
        }
    }

    /// Says whether anybody looks at the pictures of someone, as in [`Update::Picture`].
    pub fn look(&self, at: u64, on: bool) {
        match self {
            Self::Pair(call) => call.look(on),
            Self::Group(call) => call.look(Tag::from_number(at), on),
        }
    }

    /// The pictures of someone could not be shown: asks for one that stands alone.
    pub fn start_again(&self, from: u64) {
        match self {
            Self::Pair(call) => call.start_again(),
            Self::Group(call) => call.start_again(Tag::from_number(from)),
        }
    }

    /// The call, if it is between two people.
    pub fn pair(self) -> Option<Call> {
        match self {
            Self::Pair(call) => Some(call),
            Self::Group(_) => None,
        }
    }
}

/// The call that this device is making, receiving or having.
pub(super) struct ActiveCall {
    pub call: AnyCall,
    pub conversation: ConversationId,
    pub outgoing: bool,
    /// Which call it is, for both sides. If it is of a group, the room is this one.
    pub room: RoomId,
    pub state: State,
    /// Its number in the history. Missing until the other side is told.
    pub record: Option<i64>,
    pub muted: bool,
    /// Whether this device's camera is on.
    pub films: bool,
}

impl ActiveCall {
    /// Whether the person of this chat is calling because they have not heard yet that this
    /// device is calling them.
    fn crosses(&self, conversation: &ConversationId) -> bool {
        // While talking, the notice may be late. But if they have disappeared, it is a new
        // call: their program has started again.
        let there = self.state.phase != Phase::Talking || !self.state.weak;
        self.outgoing && there && self.conversation == *conversation
    }
}

/// How late the notice of a call that crossed ours can be, after ours has ended.
const LATE: Duration = Duration::from_secs(10);

/// How many calls can arrive at once. Each needs its own threads, and a contact could leave
/// thousands of false ones for a device to find when it comes back.
pub(super) const MOST: usize = 16;

/// An answered call of this device that has ended.
pub(super) struct PastCall {
    conversation: ConversationId,
    room: RoomId,
    ended: Instant,
}

#[derive(Default)]
pub(super) struct Calls {
    pub active: Option<ActiveCall>,
    /// The last one.
    past: Option<PastCall>,
    /// Every call that is arriving holds a copy.
    pub arriving: Arc<()>,
    /// The last ones that another device of this person has answered or declined, by their
    /// number in the history.
    elsewhere: VecDeque<i64>,
}

impl Calls {
    /// Another device of this person has taken care of a call. Returns it if it is ringing
    /// here.
    fn taken(&mut self, record: i64) -> Option<ActiveCall> {
        // It may be about to ring.
        self.elsewhere.push_back(record);
        if self.elsewhere.len() > MOST {
            self.elsewhere.pop_front();
        }
        self.active.take_if(|call| {
            call.record == Some(record) && !call.outgoing && call.state.phase == Phase::Ringing
        })
    }

    pub(super) fn is_taken(&self, record: i64) -> bool {
        self.elsewhere.contains(&record)
    }

    /// Whether the notice of a call that nobody is in any more was only crossing ours: the
    /// other side has left its room for ours.
    fn has_replaced(&self, conversation: &ConversationId, room: RoomId) -> bool {
        let ours = self.active.as_ref().filter(|call| call.outgoing);
        let past = self
            .past
            .as_ref()
            .filter(|call| call.ended.elapsed() < LATE);
        ours.map(|call| (&call.conversation, call.room))
            .into_iter()
            .chain(past.map(|call| (&call.conversation, call.room)))
            .any(|(with, ours)| with == conversation && ours < room)
    }
}

impl Shared {
    pub(super) fn call(self: &Arc<Self>, conversation: &ConversationId, films: bool) -> Result<()> {
        let relay = self.with_client(|client| client.call_relay(conversation))?;
        let secret = CallSecret::new()?;
        // Until the call is there its first events must wait.
        let active = &mut lock(&self.call).active;
        if active.is_some() {
            return Err(Error::InCall);
        }
        *active = Some(ActiveCall {
            call: AnyCall::Pair(
                self.clone()
                    .place_call(conversation, relay, &secret, films)?,
            ),
            conversation: conversation.clone(),
            outgoing: true,
            room: secret.room(),
            state: State::new(Phase::Reaching),
            record: None,
            muted: false,
            films,
        });
        Ok(())
    }

    fn place_call(
        self: Arc<Self>,
        conversation: &ConversationId,
        relay: RelayAddress,
        secret: &CallSecret,
        films: bool,
    ) -> Result<Call> {
        let secrets = self.with_client(|client| client.call_secrets(conversation, secret))?;
        let (conversation, ours) = (conversation.clone(), secret.clone());
        let (mut record, mut problem) = (None, None);
        let on_event = move |call: &Call, event| match event {
            call::Event::Joined => record = self.announce_call(call, &conversation, &ours),
            call::Event::Failed(error) => problem = Some(error),
            call::Event::Voice(number, voice) => (self.on_update)(Update::Voice(0, number, voice)),
            call::Event::Picture(picture) => (self.on_update)(Update::Picture(0, picture)),
            call::Event::Phase(state) => {
                let status = CallStatus {
                    conversation: conversation.clone(),
                    outgoing: true,
                    state,
                    people: None,
                    no_camera: None,
                    problem: problem.take(),
                };
                self.call_changed(ours.room(), record, status);
            }
        };
        Ok(Call::start(&relay, secrets, Side::Caller, films, on_event)?)
    }

    /// This device is in the room: tells the other side. Returns the call's number in the
    /// history.
    fn announce_call(
        &self,
        call: &Call,
        conversation: &ConversationId,
        secret: &CallSecret,
    ) -> Option<i64> {
        let record = match self.with_client(|client| client.start_call(conversation, secret)) {
            Ok(record) => record,
            Err(error) => {
                // The chat was closed a moment ago, or the disk is full.
                call.hang_up();
                self.report(error);
                return None;
            }
        };
        self.alarm.ring();
        let mut calls = lock(&self.call);
        match calls.active.as_mut().filter(|it| it.room == secret.room()) {
            Some(active) => active.record = Some(record),
            None => {
                drop(calls);
                // The other side was calling too, and theirs has taken its place.
                self.forget_call(record);
            }
        }
        Some(record)
    }

    /// Someone is calling, or was. Only the room can tell.
    pub(super) fn receive_call(
        self: Arc<Self>,
        conversation: ConversationId,
        incoming: IncomingCall,
    ) -> Result<()> {
        let IncomingCall {
            record,
            relay,
            secret,
            call: room,
        } = incoming;
        let turn = lock(&self.call).arriving.clone();
        // Besides this one and the original.
        if Arc::strong_count(&turn) - 2 >= MOST {
            (self.on_update)(Update::MissedCall(conversation));
            return Ok(());
        }
        let on_event = move |call: &Call, event| match event {
            call::Event::Joined | call::Event::Failed(_) => {}
            call::Event::Voice(number, voice) => (self.on_update)(Update::Voice(0, number, voice)),
            call::Event::Picture(picture) => (self.on_update)(Update::Picture(0, picture)),
            call::Event::Phase(state) => {
                // Kept until the call no longer needs this.
                let _ = &turn;
                // It happens once.
                if state.phase == Phase::Ringing
                    && !self.let_ring(call, &conversation, room, record)
                {
                    return;
                }
                let status = CallStatus {
                    conversation: conversation.clone(),
                    outgoing: false,
                    state,
                    people: None,
                    no_camera: None,
                    problem: None,
                };
                self.call_changed(room, Some(record), status);
            }
        };
        Call::start(&relay, vec![secret], Side::Callee, false, on_event)?;
        Ok(())
    }

    /// Decides about a caller who is there. Returns whether to ask this device's owner.
    fn let_ring(
        &self,
        call: &Call,
        conversation: &ConversationId,
        room: RoomId,
        record: i64,
    ) -> bool {
        let mut calls = lock(&self.call);
        if calls.is_taken(record) {
            call.leave();
            return false;
        }
        let mutual = calls
            .active
            .as_ref()
            .is_some_and(|it| it.crosses(conversation));
        match &calls.active {
            // Both are calling. Both choose the same room, and the call is accepted already.
            Some(ours) if mutual && ours.room < room => {
                drop(calls);
                call.leave();
                self.forget_call(record);
                return false;
            }
            Some(other) if other.conversation != *conversation => {
                call.refuse();
                return false;
            }
            // From the same person: any older call is dead on their side.
            _ => {}
        }
        let old = calls.active.replace(ActiveCall {
            call: AnyCall::Pair(call.clone()),
            conversation: conversation.clone(),
            outgoing: false,
            room,
            state: State::new(Phase::Ringing),
            record: Some(record),
            muted: false,
            films: false,
        });
        drop(calls);
        if !mutual {
            if let Some(old) = old {
                old.call.hang_up();
            }
            return true;
        }
        call.answer();
        if let Some(old) = old {
            old.call.leave();
            if let Some(record) = old.record {
                self.forget_call(record);
            }
        }
        false
    }

    /// Another device of this person has answered a call, or declined it.
    pub(super) fn call_taken(&self, conversation: ConversationId, record: i64) {
        let taken = lock(&self.call).taken(record);
        if let Some(call) = taken {
            call.call.leave();
            let group = matches!(call.call, AnyCall::Group(_));
            (self.on_update)(Update::Call(CallStatus {
                conversation: conversation.clone(),
                outgoing: false,
                state: State::new(Phase::Ended(Ending::Elsewhere)),
                people: group.then(Vec::new),
                no_camera: None,
                problem: None,
            }));
        }
        (self.on_update)(Update::Received(Event::CallElsewhere(conversation, record)));
    }

    /// This device has taken care of a call: the others of this person can stop ringing.
    pub(super) fn call_is_ours(&self, record: i64) {
        let told = self.with_client(|client| client.call_answered(record));
        self.report_if_failed(told);
        self.alarm.ring();
    }

    /// Notes a change, and tells whoever is listening if it is about the active call.
    fn call_changed(&self, room: RoomId, record: Option<i64>, status: CallStatus) {
        let ending = match status.state.phase {
            Phase::Ended(ending) => Some(ending),
            _ => None,
        };
        let mut calls = lock(&self.call);
        let current = calls.active.as_mut().filter(|call| call.room == room);
        let is_current = current.is_some();
        let before = current.map(|call| std::mem::replace(&mut call.state, status.state).phase);
        let replaced = !is_current && calls.has_replaced(&status.conversation, room);
        if is_current && ending.is_some() {
            calls.active = None;
            if status.outgoing && status.state.talked > Duration::ZERO {
                calls.past = Some(PastCall {
                    conversation: status.conversation.clone(),
                    room,
                    ended: Instant::now(),
                });
            }
        }
        drop(calls);
        let mut missed = false;
        if let (Phase::Talking, Some(record)) = (status.state.phase, record) {
            if !status.outgoing && before != Some(Phase::Talking) {
                self.call_is_ours(record);
            }
            // If the program is stopped now, at least it does not look like a missed call.
            self.save_outcome(record, outcome(Ending::HungUp, &status));
        }
        if let (Some(ending), Some(record)) = (ending, record) {
            let outcome = outcome(ending, &status);
            let elsewhere = ending == Ending::Elsewhere;
            let unanswered = outcome == CallOutcome::Unanswered && !elsewhere;
            missed = !status.outgoing && unanswered && !replaced;
            match replaced {
                true => self.forget_call(record),
                false => self.save_outcome(record, outcome),
            }
        }
        let conversation = status.conversation.clone();
        if is_current {
            (self.on_update)(Update::Call(status));
        }
        if missed {
            (self.on_update)(Update::MissedCall(conversation));
        }
    }

    fn save_outcome(&self, record: i64, outcome: CallOutcome) {
        let saved = self.with_client(|client| client.call_ended(record, outcome));
        self.report_if_failed(saved);
        // The other devices of this person are told.
        self.alarm.ring();
    }

    pub(super) fn forget_call(&self, record: i64) {
        let forgotten = self.with_client(|client| client.forget_call(record));
        self.report_if_failed(forgotten);
    }

    pub(super) fn report_if_failed(&self, result: Result<()>) {
        if let Err(error) = result {
            self.report(error);
        }
    }
}

fn outcome(ending: Ending, status: &CallStatus) -> CallOutcome {
    match ending {
        Ending::HungUp | Ending::Lost => {
            let seconds = status.state.talked.as_secs();
            CallOutcome::Answered(u32::try_from(seconds).unwrap_or(u32::MAX))
        }
        Ending::Declined => CallOutcome::Declined,
        Ending::Busy if status.outgoing => CallOutcome::Busy,
        // This device was in another call: its owner should know.
        // And the one that has answered will say how it went.
        Ending::Busy | Ending::Unanswered | Ending::Failed | Ending::Elsewhere => {
            CallOutcome::Unanswered
        }
    }
}

#[cfg(test)]
mod tests {
    use tacita_core::store::Store;

    use super::*;

    fn relay() -> RelayAddress {
        RelayAddress::new([1; 32], "relay.example").unwrap()
    }

    fn chats() -> [ConversationId; 2] {
        let open = || Client::open(Store::in_memory().unwrap()).unwrap();
        let mut client = open();
        [open(), open()].map(|mut other| {
            let invite = other.invite(&relay()).unwrap();
            client.accept(&invite, &relay()).unwrap()
        })
    }

    #[test]
    fn a_new_call_from_someone_who_has_disappeared_does_not_cross_ours() {
        let [alice, bob] = chats();
        let secret = CallSecret::new().unwrap();
        let room = secret.room();
        let mut ours = ActiveCall {
            call: AnyCall::Pair(
                Call::start(&relay(), vec![secret], Side::Caller, false, |_, _| {}).unwrap(),
            ),
            muted: false,
            films: false,
            conversation: alice.clone(),
            outgoing: true,
            room,
            state: State::new(Phase::Ringing),
            record: None,
        };
        assert!(ours.crosses(&alice) && !ours.crosses(&bob));
        ours.state.phase = Phase::Talking;
        assert!(ours.crosses(&alice), "the notice may be late");
        ours.state.weak = true;
        assert!(!ours.crosses(&alice));
        ours.state.weak = false;
        ours.outgoing = false;
        assert!(!ours.crosses(&alice));
    }

    #[test]
    fn only_the_room_that_was_left_counts_as_replaced() {
        let [alice, bob] = chats();
        let mut rooms = [(); 3].map(|()| CallSecret::new().unwrap().room());
        rooms.sort();
        let [low, ours, high] = rooms;
        let mut calls = Calls::default();
        assert!(!calls.has_replaced(&alice, high));
        calls.past = Some(PastCall {
            conversation: alice.clone(),
            room: ours,
            ended: Instant::now(),
        });
        // Both sides prefer the lower one.
        assert!(calls.has_replaced(&alice, high));
        assert!(!calls.has_replaced(&alice, low));
        assert!(!calls.has_replaced(&bob, high));
    }
}
