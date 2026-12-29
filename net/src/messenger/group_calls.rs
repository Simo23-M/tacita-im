//! The calls of groups that this device is in, or could enter. See ADR 0031.

use tacita_core::client::calls::OpenCall;

use super::calls::{ActiveCall, AnyCall};
use super::*;
use crate::group_call::{self, Entrance, GroupCall};

/// How long the relay may take to notice that a device has left.
const LEAVING: Duration = Duration::from_secs(1);

impl Shared {
    /// Enters the call that is going on in a group, or starts one.
    pub(super) fn call_group(self: &Arc<Self>, group: &ConversationId) -> Result<()> {
        let calls = self.with_client(|client| client.open_group_calls(group))?;
        let relay = self.with_client(|client| client.group_relay(group))?;
        // If the relay cannot be reached, starting one will say why.
        let open = |call: &OpenCall| group_call::is_open(&relay, call.room).unwrap_or(false);
        let current = calls.into_iter().find(open);
        let (room, entrance) = match current {
            Some(call) => (call.room, Entrance::Join),
            None => (RoomId::new()?, Entrance::Start),
        };
        // Until the call is there its first events must wait.
        let active = &mut lock(&self.call).active;
        if active.is_some() {
            return Err(Error::InCall);
        }
        let record = current.map(|call| call.record);
        let call = self.run_group_call(group, room, entrance, record)?;
        *active = Some(ActiveCall {
            call: AnyCall::Group(call),
            conversation: group.clone(),
            outgoing: true,
            room,
            state: State::new(Phase::Reaching),
            record,
            muted: false,
            films: false,
        });
        Ok(())
    }

    fn run_group_call(
        self: &Arc<Self>,
        group: &ConversationId,
        room: RoomId,
        entrance: Entrance,
        mut record: Option<i64>,
    ) -> Result<GroupCall> {
        let (relay, cipher) = self.with_client(|client| client.enter_group_call(group, room))?;
        let turn = (entrance == Entrance::Ring).then(|| lock(&self.call).arriving.clone());
        let (this, group) = (self.clone(), group.clone());
        let mut problem = None;
        let mut ringing = false;
        let on_event = move |call: &GroupCall, event| match event {
            group_call::Event::Joined if entrance == Entrance::Start => {
                record = this.announce_group_call(call, &group, room);
            }
            group_call::Event::Joined => {}
            group_call::Event::Failed(error) => problem = Some(error),
            group_call::Event::Voice(from, number, voice) => {
                (this.on_update)(Update::Voice(from.to_number(), number, voice));
            }
            group_call::Event::Picture(from, picture) => {
                (this.on_update)(Update::Picture(from.to_number(), picture));
            }
            group_call::Event::Changed(state) => {
                // Kept until the call no longer needs this.
                let _ = &turn;
                if entrance == Entrance::Ring
                    && state.phase == Phase::Ringing
                    && !std::mem::replace(&mut ringing, true)
                    && !this.let_group_ring(call, &group, room, record)
                {
                    return;
                }
                let status = CallStatus {
                    conversation: group.clone(),
                    outgoing: entrance != Entrance::Ring,
                    state: State {
                        weak: state.weak,
                        talked: state.talked,
                        ..State::new(state.phase)
                    },
                    people: Some(state.people),
                    no_camera: state.no_camera,
                    problem: problem.take(),
                };
                this.group_call_changed(room, record, status);
            }
        };
        Ok(GroupCall::start(relay, room, cipher, entrance, on_event)?)
    }

    /// This device is in the room: tells the others. Returns the call's number in the
    /// history.
    fn announce_group_call(
        &self,
        call: &GroupCall,
        group: &ConversationId,
        room: RoomId,
    ) -> Option<i64> {
        let record = match self.with_client(|client| client.start_group_call(group, room)) {
            Ok(record) => record,
            Err(error) => {
                // This device was removed a moment ago, or the disk is full.
                call.hang_up();
                self.report(error);
                return None;
            }
        };
        self.alarm.ring();
        let mut calls = lock(&self.call);
        if let Some(active) = calls.active.as_mut().filter(|it| it.room == room) {
            active.record = Some(record);
        }
        Some(record)
    }

    /// Someone has started a call in a group, now or long ago.
    pub(super) fn receive_group_call(
        self: &Arc<Self>,
        group: &ConversationId,
        incoming: OpenCall,
    ) -> Result<()> {
        let OpenCall { record, room } = incoming;
        let calls = lock(&self.call);
        let ours = (calls.active.as_ref()).filter(|call| call.conversation == *group);
        let ours = ours.map(|call| call.room);
        let too_many = Arc::strong_count(&calls.arriving) > calls::MOST;
        drop(calls);
        match ours {
            // Two started at once, and those in the other come here: see `follow_to`.
            // Or it is the same, told again.
            Some(ours) if ours <= room => self.forget_call(record),
            Some(ours) => self.follow_to(group, incoming, ours)?,
            None if too_many => {
                (self.on_update)(Update::MissedCall(group.clone()));
            }
            None => drop(self.run_group_call(group, room, Entrance::Ring, Some(record))?),
        }
        (self.on_update)(Update::Received(Event::Group(group.clone())));
        Ok(())
    }

    /// Leaves the call in the room `ours` for another of the same group, if somebody is
    /// there. The others do the same, and all end up in the room with the lowest number.
    fn follow_to(
        self: &Arc<Self>,
        group: &ConversationId,
        to: OpenCall,
        ours: RoomId,
    ) -> Result<()> {
        let relay = self.with_client(|client| client.group_relay(group))?;
        if !group_call::is_open(&relay, to.room)? {
            return self.with_client(|client| client.group_call_over(to.record));
        }
        let calls = &mut lock(&self.call);
        let Some(old) = calls.active.as_mut().filter(|call| call.room == ours) else {
            return Ok(());
        };
        let call = self.run_group_call(group, to.room, Entrance::Join, Some(to.record))?;
        call.mute(old.muted);
        call.film(old.films);
        old.call.leave();
        old.call = AnyCall::Group(call);
        old.room = to.room;
        old.state = State::new(Phase::Reaching);
        let left = old.record.replace(to.record);
        if let Some(left) = left {
            self.forget_call(left);
        }
        Ok(())
    }

    /// Decides about a call that someone is in. Returns whether to ask this device's owner.
    fn let_group_ring(
        &self,
        call: &GroupCall,
        group: &ConversationId,
        room: RoomId,
        record: Option<i64>,
    ) -> bool {
        let mut calls = lock(&self.call);
        if record.is_some_and(|record| calls.is_taken(record)) {
            call.leave();
            return false;
        }
        if calls.active.is_some() {
            drop(calls);
            call.leave();
            // It is still possible to enter later.
            (self.on_update)(Update::MissedCall(group.clone()));
            return false;
        }
        calls.active = Some(ActiveCall {
            call: AnyCall::Group(call.clone()),
            conversation: group.clone(),
            outgoing: false,
            room,
            state: State::new(Phase::Ringing),
            record,
            muted: false,
            films: false,
        });
        true
    }

    /// Notes a change, and tells whoever is listening if it is about the active call.
    fn group_call_changed(self: &Arc<Self>, room: RoomId, record: Option<i64>, status: CallStatus) {
        let ending = match status.state.phase {
            Phase::Ended(ending) => Some(ending),
            _ => None,
        };
        let mut calls = lock(&self.call);
        let current = calls.active.as_mut().filter(|call| call.room == room);
        let is_current = current.is_some();
        let before = current.map(|call| std::mem::replace(&mut call.state, status.state).phase);
        if is_current && ending.is_some() {
            calls.active = None;
        }
        drop(calls);
        let group = status.conversation.clone();
        let talked = status.state.talked;
        let decided = matches!(
            status.state.phase,
            Phase::Talking | Phase::Ended(Ending::Declined)
        );
        if let (Some(Phase::Ringing), true, Some(record)) = (before, decided, record) {
            self.call_is_ours(record);
        }
        let missed = !status.outgoing
            && talked == Duration::ZERO
            && matches!(ending, Some(Ending::Unanswered | Ending::Failed));
        if let (Some(_), Some(record), true) = (ending, record, talked > Duration::ZERO) {
            // Also a moment counts as having been there.
            let seconds = u32::try_from(talked.as_secs()).unwrap_or(u32::MAX).max(1);
            let saved = self.with_client(|client| client.left_group_call(record, seconds));
            self.report_if_failed(saved);
        }
        if is_current {
            (self.on_update)(Update::Call(status));
        }
        if missed {
            (self.on_update)(Update::MissedCall(group.clone()));
        }
        if ending.is_some() {
            let shared = self.clone();
            thread::spawn(move || {
                thread::sleep(LEAVING);
                shared.check_group_calls(&group);
            });
        }
    }

    /// Finds out which calls of a group are over.
    pub(super) fn check_group_calls(&self, group: &ConversationId) {
        let active = lock(&self.call).active.as_ref().map(|call| call.room);
        let look = || {
            let relay = self.with_client(|client| client.group_relay(group))?;
            for call in self.with_client(|client| client.open_group_calls(group))? {
                if Some(call.room) != active && !group_call::is_open(&relay, call.room)? {
                    self.with_client(|client| client.group_call_over(call.record))?;
                    (self.on_update)(Update::Received(Event::Group(group.clone())));
                }
            }
            Ok(())
        };
        if let Err(error) = look() {
            self.report(error);
        }
    }

    /// A group has changed, and with it the key of its call.
    pub(super) fn follow_group(&self, group: &ConversationId) {
        let calls = lock(&self.call);
        let active = (calls.active.as_ref()).filter(|call| call.conversation == *group);
        let Some((AnyCall::Group(call), room)) = active.map(|it| (it.call.clone(), it.room)) else {
            return;
        };
        drop(calls);
        match self.with_client(|client| client.group_call_key(group, room)) {
            Ok(key) => call.renew(key),
            // This device has been removed.
            Err(_) => call.hang_up(),
        }
    }
}
