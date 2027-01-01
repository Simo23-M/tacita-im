//! Encrypted groups with MLS. See ADR 0022.
//!
//! Everything the members must agree on is inside the MLS group, signed and the same
//! for all: the [`Rules`] in the group's context, and each member's [`Card`] in its
//! leaf. Whoever changes them sends a *commit*, which starts a new epoch. Every device
//! judges every commit by itself with `is_allowed`, so not even an administrator with
//! a modified app can do more than the rules say.
//!
//! A person can have several devices, each a member with its own keys. The first is the
//! person's identity, and signs for the others: see [`Owner`]. So the members are devices,
//! while administrators and everything that people see are persons. See ADR 0039.
//!
//! Only one commit can follow each epoch. Before sending one, a device writes it in the
//! epoch's *slot* on the relay, which only the first to come can fill.

use openmls::prelude::{
    Capabilities, CapabilitiesPolicy, Extension, ExtensionType, Extensions, GroupContext,
    KeyPackage, LeafNode, LeafNodeIndex, LeafNodeLifetimePolicy, LeafNodeParameters, MlsGroup,
    MlsGroupCreateConfig, MlsGroupJoinConfig, OpenMlsProvider as _, ProcessMessageError,
    ProcessedMessageContent, Proposal, ProtocolMessage, ProtocolVersion,
    RequiredCapabilitiesExtension, Sender, StagedCommit, StagedWelcome, UnknownExtension,
};

use super::{
    CIPHERSUITE, ConversationId, Device, Identity, SIGNATURE_LEN, decode, decode_key_package,
    decode_welcome, encode, welcome_error,
};
use crate::address::RelayAddress;
use crate::call::RoomId;
use crate::client::timer::MAX_LASTING;
use crate::content::clean_name;
use crate::group_call::{GroupKey, KEY_LEN};
use crate::mailbox::{Destination, Mailbox};
use crate::{Error, Result};

/// Each message is sent once to every member, so large groups would cost too much.
pub const MAX_MEMBERS: usize = 32;

/// Of one person, the first included.
pub const MAX_DEVICES: usize = 5;

/// Of all the members together, for the same reason as [`MAX_MEMBERS`].
const MAX_LEAVES: usize = 64;

/// Numbers in MLS's range for private use.
const RULES: u16 = 0xF7AD;
const CARD: u16 = 0xF7AE;
/// Not an extension: who lists it understands members that have an [`Owner`].
const OWNERS: u16 = 0xF7AF;
/// The same for groups whose messages disappear: see [`Rules::lasting`].
const TIMERS: u16 = 0xF7B0;

/// First byte of rules and cards, so that their format can change.
const VERSION: u8 = 1;
/// Of the card of a device that has an [`Owner`].
const OWNED: u8 = 2;
/// Of rules with a [`Rules::lasting`].
const TIMED: u8 = 2;

/// What an owner signs, before their identity and that of the device.
const VOUCH: &[u8] = b"tacita device v1";

/// An Ed25519 public key.
const IDENTITY_LEN: usize = 32;

/// Instead of whether the group is open: see [`Rules::pair`].
const PAIR: u8 = 2;

/// How many changes to the group a message may be late by and still be read. More would
/// keep old keys for longer.
const PAST_EPOCHS: usize = 16;

/// Lifetimes depend on each phone's clock. If they decided which commits are valid, a
/// wrong clock would separate a member from the others.
const ANY_AGE: LeafNodeLifetimePolicy = LeafNodeLifetimePolicy::Skip;

/// What applies to the whole group.
#[derive(Clone, PartialEq, Eq)]
pub struct Rules {
    pub name: String,
    /// Those who can change the rules and the members. Never empty.
    pub admins: Vec<Identity>,
    /// Whether the others can add people too.
    pub open: bool,
    /// Whether it is the chat of two people with several devices. Then nobody else can ever
    /// enter, and these rules never change.
    pub pair: bool,
    /// How many seconds the next messages last, or zero for ever. See ADR 0044.
    pub lasting: u32,
}

/// Whose device it is, if it is not their first: that one has signed for it.
#[derive(Clone, PartialEq, Eq)]
pub struct Owner {
    pub person: Identity,
    pub(crate) signature: [u8; SIGNATURE_LEN],
}

impl Owner {
    /// Fails if the owner has not signed for this device.
    pub(crate) fn check(&self, device: &Identity) -> Result<()> {
        if self.person == *device || self.person.as_bytes().len() != IDENTITY_LEN {
            return Err(Error::Rejected);
        }
        let message = vouch(&self.person, device);
        self.person.check(&message, &self.signature)
    }
}

fn vouch(person: &Identity, device: &Identity) -> Vec<u8> {
    [VOUCH, person.as_bytes(), device.as_bytes()].concat()
}

/// What a member tells the others about itself.
#[derive(Clone, PartialEq, Eq)]
pub struct Card {
    /// Chosen by the member: only the identity proves who it is.
    pub name: String,
    /// Where the member receives the messages of this group.
    pub destination: Destination,
    pub owner: Option<Owner>,
}

/// One device of someone.
#[derive(Clone, PartialEq, Eq)]
pub struct Member {
    pub identity: Identity,
    pub card: Card,
}

impl Member {
    /// Whose device it is: the identity of their first one.
    pub fn person(&self) -> &Identity {
        match &self.card.owner {
            Some(owner) => &owner.person,
            None => &self.identity,
        }
    }
}

/// The state of a group in one epoch.
#[derive(Clone, PartialEq, Eq)]
pub struct Roster {
    pub rules: Rules,
    pub members: Vec<Member>,
}

impl Roster {
    pub fn member(&self, identity: &Identity) -> Option<&Member> {
        self.members.iter().find(|m| m.identity == *identity)
    }

    pub fn is_admin(&self, person: &Identity) -> bool {
        self.rules.admins.contains(person)
    }

    pub fn may_add(&self, person: &Identity) -> bool {
        self.is_admin(person) || self.rules.open
    }

    /// The people, each once, in the order in which they entered.
    pub fn people(&self) -> Vec<&Identity> {
        let mut people = Vec::new();
        for member in &self.members {
            if !people.contains(&member.person()) {
                people.push(member.person());
            }
        }
        people
    }

    pub fn has(&self, person: &Identity) -> bool {
        self.devices_of(person).next().is_some()
    }

    pub fn devices_of(&self, person: &Identity) -> impl Iterator<Item = &Member> {
        let theirs = move |member: &&Member| member.person() == person;
        self.members.iter().filter(theirs)
    }

    /// How someone is called here: what their first device says, if it is here.
    pub fn name_of(&self, person: &Identity) -> &str {
        let first = self.member(person);
        let any = first.or_else(|| self.devices_of(person).next());
        any.map_or("", |member| &member.card.name)
    }
}

/// Something to change in a group.
#[derive(Clone, PartialEq, Eq)]
pub enum Change {
    /// The key package that the person made for this group.
    Add(Vec<u8>),
    /// A person, with all their devices.
    Remove(Identity),
    /// One device, of the same person.
    RemoveDevice(Identity),
    Rename(String),
    Admin(Identity, bool),
    Open(bool),
    /// How many seconds the next messages last, or zero for ever.
    Lasting(u32),
    /// Changes this member's name, or with `None` only its keys.
    Renew(Option<String>),
}

const ADD: u8 = 0;
const REMOVE: u8 = 1;
const RENAME: u8 = 2;
const APPOINT: u8 = 3;
const DISMISS: u8 = 4;
const OPEN: u8 = 5;
const RESTRICT: u8 = 6;
const RENEW: u8 = 7;
const INTRODUCE: u8 = 8;
const REMOVE_DEVICE: u8 = 9;
const LAST: u8 = 10;

/// How a change waits in this device's database. It is never sent in this form.
impl Change {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let number;
        let (kind, data) = match self {
            Self::Add(key_package) => (ADD, key_package.as_slice()),
            Self::Remove(identity) => (REMOVE, identity.as_bytes()),
            Self::RemoveDevice(identity) => (REMOVE_DEVICE, identity.as_bytes()),
            Self::Rename(name) => (RENAME, name.as_bytes()),
            Self::Admin(identity, true) => (APPOINT, identity.as_bytes()),
            Self::Admin(identity, false) => (DISMISS, identity.as_bytes()),
            Self::Open(true) => (OPEN, &[][..]),
            Self::Open(false) => (RESTRICT, &[][..]),
            Self::Lasting(seconds) => {
                number = seconds.to_be_bytes();
                (LAST, &number[..])
            }
            Self::Renew(None) => (RENEW, &[][..]),
            Self::Renew(Some(name)) => (INTRODUCE, name.as_bytes()),
        };
        [&[kind], data].concat()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let (kind, data) = bytes.split_first().ok_or(Error::Damaged)?;
        let name = || String::from_utf8(data.to_vec()).map_err(|_| Error::Damaged);
        let identity = || Identity::from_bytes(data);
        Ok(match *kind {
            ADD => Self::Add(data.to_vec()),
            REMOVE => Self::Remove(identity()),
            REMOVE_DEVICE => Self::RemoveDevice(identity()),
            RENAME => Self::Rename(name()?),
            APPOINT => Self::Admin(identity(), true),
            DISMISS => Self::Admin(identity(), false),
            OPEN => Self::Open(true),
            RESTRICT => Self::Open(false),
            LAST => {
                let seconds = data.try_into().map_err(|_| Error::Damaged)?;
                Self::Lasting(u32::from_be_bytes(seconds))
            }
            RENEW => Self::Renew(None),
            INTRODUCE => Self::Renew(Some(name()?)),
            _ => return Err(Error::Damaged),
        })
    }
}

/// A change ready to be proposed to the group.
pub struct Commit {
    /// For those who are already members.
    pub commit: Vec<u8>,
    /// For the person added, if any.
    pub welcome: Option<Vec<u8>>,
}

struct Plan {
    after: Roster,
    adds: Option<KeyPackage>,
    removes: Vec<LeafNodeIndex>,
}

/// What a message received in a group turned out to be.
pub enum Incoming {
    Message(Identity, Vec<u8>),
    /// The member has changed the group, which is now in the next epoch.
    Changed(Identity),
    /// It is from an epoch that this device has not reached yet.
    Early,
    /// A commit for an epoch that has already ended.
    Late,
}

/// Whether `by` can turn `before` into `after`. Both who sends a commit and who receives
/// it ask here.
fn is_allowed(before: &Roster, by: &Identity, after: &Roster) -> bool {
    let Some(author) = before.member(by) else {
        return false;
    };
    let person = author.person();
    let relay = author.card.destination.address().relay();
    let unique = |identities: Vec<&Identity>| {
        let mut sorted: Vec<_> = identities.iter().map(|i| i.as_bytes()).collect();
        sorted.sort_unstable();
        sorted.windows(2).all(|pair| pair[0] != pair[1])
    };
    let admins = &after.rules.admins;
    let people = after.people();
    let makes_sense = after.members.len() <= MAX_LEAVES
        && people.len() <= MAX_MEMBERS
        && (people.iter()).all(|person| after.devices_of(person).count() <= MAX_DEVICES)
        && unique(after.members.iter().map(|m| &m.identity).collect())
        && unique(admins.iter().collect())
        && !admins.is_empty()
        && admins.iter().all(|admin| after.has(admin))
        // Contacting another relay would show it people's IP addresses (ADR 0007).
        && (after.members.iter()).all(|m| m.card.destination.address().relay() == relay)
        // MLS does not let members remove themselves.
        && after.member(by).is_some();
    if !makes_sense {
        return false;
    }

    // Everyone decides about their own devices, and nobody else about one alone.
    let theirs = |member: &&Member| member.person() != person;
    let gone = (before.members.iter()).filter(|m| after.member(&m.identity).is_none());
    // Only the first removes the others: whoever steals another cannot lock its owner out.
    if by != person && gone.clone().any(|member| member.person() == person) {
        return false;
    }
    let mut removed = gone.filter(theirs);
    let mut added = (after.members.iter())
        .filter(|member| before.member(&member.identity).is_none())
        .filter(theirs);
    if before.rules.pair {
        let completes = before.people().len() == 1 && people.len() == 2;
        if before.rules != after.rules
            || removed.next().is_some()
            || (added.next().is_some() && !completes)
        {
            return false;
        }
    }
    let removes = removed.clone().next().is_some();
    let adds = added.clone().next().is_some();
    if !removed.all(|member| !after.has(member.person()))
        || !added.all(|member| !before.has(member.person()))
    {
        return false;
    }
    for member in &after.members {
        let Some(previous) = before.member(&member.identity) else {
            continue;
        };
        // The address never changes, and only its owner changes a name.
        if previous.card.destination != member.card.destination
            || previous.card.owner != member.card.owner
            || (previous.card.name != member.card.name && member.identity != *by)
        {
            return false;
        }
    }
    before.rules.pair
        || ((!adds || before.may_add(person))
            && (before.is_admin(person) || (!removes && before.rules == after.rules)))
}

impl Device<'_> {
    /// Creates a group with this device as its only member, and its owner as administrator.
    pub fn create_group(&self, name: &str, card: &Card) -> Result<ConversationId> {
        self.create(card, |person| Rules {
            name: clean_name(name),
            admins: vec![person],
            open: false,
            pair: false,
            lasting: 0,
        })
    }

    /// The same for the chat with one other person.
    pub fn create_pair(&self, card: &Card) -> Result<ConversationId> {
        self.create(card, |person| Rules {
            name: String::new(),
            admins: vec![person],
            open: false,
            pair: true,
            lasting: 0,
        })
    }

    /// Signs that another device has the same owner as this one, their first.
    pub(crate) fn vouch_for(&self, device: &Identity) -> Result<Owner> {
        let person = self.identity();
        let signature = self.sign(&vouch(&person, device))?;
        Ok(Owner { person, signature })
    }

    fn create(&self, card: &Card, rules: impl FnOnce(Identity) -> Rules) -> Result<ConversationId> {
        let person = match &card.owner {
            Some(owner) => owner.person.clone(),
            None => self.identity(),
        };
        let rules = rules(person);
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(CIPHERSUITE)
            .use_ratchet_tree_extension(true)
            .max_past_epochs(PAST_EPOCHS)
            .capabilities(capabilities())
            .capabilities_policy(CapabilitiesPolicy::Widen)
            .with_group_context_extensions(rules.to_extensions()?)
            .with_leaf_node_extensions(card.to_extensions()?)
            .map_err(|_| Error::Crypto("describe member"))?
            .build();
        let group = MlsGroup::new(&self.provider, &self.signer, &config, self.credential())
            .map_err(|_| Error::Crypto("create group"))?;
        Ok(ConversationId::of(&group))
    }

    /// Creates a single-use key package with which a member can add this device.
    pub fn group_key_package(&self, card: &Card) -> Result<Vec<u8>> {
        let bundle = KeyPackage::builder()
            .leaf_node_capabilities(capabilities())
            .capabilities_policy(CapabilitiesPolicy::Widen)
            .leaf_node_extensions(card.to_extensions()?)
            .build(CIPHERSUITE, &self.provider, &self.signer, self.credential())
            .map_err(|_| Error::Crypto("create key package"))?;
        encode(&bundle.key_package().clone().into())
    }

    /// Who made a key package for a group. Fails with [`Error::Unsupported`] if they would
    /// not understand that others have several devices.
    pub fn read_group_key_package(&self, key_package: &[u8]) -> Result<Member> {
        let key_package = self.check_key_package(key_package)?;
        if !understands(key_package.leaf_node(), OWNERS) {
            return Err(Error::Unsupported);
        }
        read_leaf(key_package.leaf_node())
    }

    /// Joins `group`, but only if the welcome comes from `inviter` or another device of
    /// theirs: anyone who knows the address could send another.
    pub fn join_group(
        &self,
        welcome: &[u8],
        group: &ConversationId,
        inviter: &Identity,
    ) -> Result<()> {
        let config = MlsGroupJoinConfig::builder()
            .max_past_epochs(PAST_EPOCHS)
            .use_ratchet_tree_extension(true)
            .build();
        let staged =
            StagedWelcome::build_from_welcome(&self.provider, &config, decode_welcome(welcome)?)
                .map_err(welcome_error)?
                .leaf_node_lifetime_policy(ANY_AGE)
                .build()
                .map_err(welcome_error)?;
        let sender = staged.welcome_sender().map_err(|_| Error::Rejected)?;
        let expected = staged.group_context().group_id().as_slice() == group.as_bytes()
            && match read_leaf(sender)? {
                member if member.identity == *inviter => true,
                member => member.person() == inviter,
            };
        if !expected {
            return Err(Error::Rejected);
        }
        let joined = staged.into_group(&self.provider).map_err(welcome_error)?;
        // An error undoes the whole transaction, and the group with it.
        read_roster(&joined).map(drop)
    }

    pub fn roster(&self, group: &ConversationId) -> Result<Roster> {
        read_roster(&self.group(group)?)
    }

    /// Whether every member understands that people can have several devices.
    pub fn knows_owners(&self, group: &ConversationId) -> Result<bool> {
        Ok(all_understand(&self.group(group)?, OWNERS))
    }

    /// Whether every member understands that messages can disappear.
    pub fn knows_timers(&self, group: &ConversationId) -> Result<bool> {
        Ok(all_understand(&self.group(group)?, TIMERS))
    }

    /// Whether this device still has to tell the group what it understands.
    pub fn hides_skills(&self, group: &ConversationId) -> Result<bool> {
        let group = self.group(group)?;
        let leaf = group.own_leaf_node();
        Ok(!leaf.is_some_and(|leaf| [OWNERS, TIMERS].iter().all(|&kind| understands(leaf, kind))))
    }

    /// Whether this device is still a member.
    pub fn is_member(&self, group: &ConversationId) -> Result<bool> {
        Ok(self.group(group)?.is_active())
    }

    /// Prepares a change, which has no effect until [`Device::apply`]. `None` if it is not
    /// possible, or no longer: for example, someone else has already done it.
    pub fn propose(&self, id: &ConversationId, change: &Change) -> Result<Option<Commit>> {
        let mut group = self.group(id)?;
        let before = read_roster(&group)?;
        let Some(plan) = self.plan(&group, &before, change)? else {
            return Ok(None);
        };
        let after = plan.after;
        // A renewal is worth making even though the roster stays the same.
        let pointless = after == before && !matches!(change, Change::Renew(None));
        // An older version would refuse the change, and stay behind.
        if after.members.iter().any(|m| m.card.owner.is_some()) && !self.knows_owners(id)? {
            return Ok(None);
        }
        if after.rules.lasting > 0 {
            let new = plan.adds.as_ref().map(KeyPackage::leaf_node);
            if !all_understand(&group, TIMERS) || new.is_some_and(|leaf| !understands(leaf, TIMERS))
            {
                return Ok(None);
            }
        }
        if pointless || !is_allowed(&before, &self.identity(), &after) {
            return Ok(None);
        }

        let mut commit = group
            .commit_builder()
            // Every commit also renews its author's keys (ADR 0018).
            .force_self_update(true)
            .leaf_node_lifetime_policy(ANY_AGE)
            .propose_adds(plan.adds)
            .propose_removals(plan.removes);
        if after.rules != before.rules {
            commit = commit
                .propose_group_context_extensions(after.rules.to_extensions()?)
                .map_err(|_| Error::Crypto("change group rules"))?;
        }
        let mut parameters = LeafNodeParameters::builder()
            .with_capabilities(capabilities())
            .with_capabilities_policy(CapabilitiesPolicy::Widen);
        if let Change::Renew(Some(_)) = change
            && let Some(me) = after.member(&self.identity())
        {
            parameters = parameters.with_extensions(me.card.to_extensions()?);
        }
        commit = commit.leaf_node_parameters(parameters.build());
        let failed = |_| Error::Crypto("change group");
        let bundle = commit
            .load_psks(self.provider.storage())
            .map_err(|_| Error::Crypto("change group"))?
            .build(
                self.provider.rand(),
                self.provider.crypto(),
                &self.signer,
                |_| true,
            )
            .map_err(|_| Error::Crypto("change group"))?
            .stage_commit(&self.provider)
            .map_err(failed)?;
        let welcome = bundle.to_welcome_msg().as_ref().map(encode).transpose()?;
        Ok(Some(Commit {
            commit: encode(bundle.commit())?,
            welcome,
        }))
    }

    /// What a change would do, or `None` if it is about someone who is not a member.
    fn plan(&self, group: &MlsGroup, before: &Roster, change: &Change) -> Result<Option<Plan>> {
        let mut after = before.clone();
        let (mut adds, mut removes) = (None, Vec::new());
        match change {
            Change::Add(key_package) => {
                let key_package = self.check_key_package(key_package)?;
                after.members.push(read_leaf(key_package.leaf_node())?);
                adds = Some(key_package);
            }
            Change::Remove(person) => {
                after.members.retain(|member| member.person() != person);
                after.rules.admins.retain(|admin| admin != person);
            }
            Change::RemoveDevice(device) => {
                after.members.retain(|member| member.identity != *device);
            }
            Change::Rename(name) => after.rules.name = clean_name(name),
            Change::Admin(identity, true) => {
                if !after.is_admin(identity) {
                    after.rules.admins.push(identity.clone());
                }
            }
            Change::Admin(identity, false) => after.rules.admins.retain(|a| a != identity),
            Change::Open(open) => after.rules.open = *open,
            Change::Lasting(seconds) => after.rules.lasting = *seconds,
            Change::Renew(None) => {}
            Change::Renew(Some(name)) => {
                let me = self.identity();
                for member in &mut after.members {
                    if member.identity == me {
                        member.card.name = clean_name(name);
                    }
                }
            }
        }
        for member in &before.members {
            if after.member(&member.identity).is_none() {
                let Some(index) = find(group, &member.identity) else {
                    return Ok(None);
                };
                removes.push(index);
            }
        }
        Ok(Some(Plan {
            after,
            adds,
            removes,
        }))
    }

    /// Applies the change prepared last: it is now part of the group's history.
    pub fn apply(&self, id: &ConversationId) -> Result<()> {
        self.group(id)?
            .merge_pending_commit(&self.provider)
            .map_err(|_| Error::Crypto("apply change"))
    }

    /// Forgets the change prepared last, if any.
    pub fn withdraw(&self, id: &ConversationId) -> Result<()> {
        Ok(self
            .group(id)?
            .clear_pending_commit(self.provider.storage())?)
    }

    /// Where the commit that follows the current epoch must be written, and with which
    /// key. Only members can compute it, and nobody can link it to the group. If someone
    /// fills it with something invalid, everyone goes on to the next `attempt`.
    pub fn slot(&self, id: &ConversationId, relay: &RelayAddress, attempt: u32) -> Result<Mailbox> {
        let secret = self.group(id)?.export_secret(
            self.provider.crypto(),
            "tacita slot",
            &attempt.to_be_bytes(),
            Mailbox::SECRET_LEN,
        );
        let secret = secret.map_err(|_| Error::Crypto("find slot"))?;
        Mailbox::from_secret(relay, secret.as_slice())
    }

    /// What protects a call of the group in this epoch.
    pub fn call_key(&self, id: &ConversationId, room: RoomId) -> Result<GroupKey> {
        let group = self.group(id)?;
        let crypto = self.provider.crypto();
        let key = group.export_secret(crypto, "tacita call", &room.to_bytes(), KEY_LEN);
        let key = key.map_err(|_| Error::Crypto("find the key of a call"))?;
        let members = read_roster(&group)?.members.into_iter();
        Ok(GroupKey {
            epoch: group.epoch().as_u64(),
            key: key.as_slice().try_into().map_err(|_| Error::Damaged)?,
            members: members.map(|member| member.identity).collect(),
        })
    }

    /// Encrypts a message once for all the members.
    pub fn encrypt_to_group(&self, id: &ConversationId, plaintext: &[u8]) -> Result<Vec<u8>> {
        let message = self
            .group(id)?
            .create_message(&self.provider, &self.signer, plaintext)
            .map_err(|_| Error::Crypto("encrypt"))?;
        encode(&message)
    }

    /// Reads a message or applies a commit. If this device was preparing a change of its
    /// own, a commit from someone else undoes it.
    pub fn read_from_group(&self, id: &ConversationId, message: &[u8]) -> Result<Incoming> {
        let mut group = self.group(id)?;
        let message = decode(message)?.try_into_protocol_message();
        let message: ProtocolMessage = message.map_err(|_| Error::Malformed)?;
        if message.group_id() != group.group_id() {
            return Err(Error::Rejected);
        }
        if message.epoch() > group.epoch() {
            return Ok(Incoming::Early);
        }
        if message.epoch() < group.epoch() && message.is_handshake_message() {
            return Ok(Incoming::Late);
        }

        // An older message is from someone who was a member then, and may not be now.
        let late = message.epoch() < group.epoch();
        let processed = group
            .process_message_with_lifetime_policy(&self.provider, message, ANY_AGE)
            .map_err(|error| match error {
                ProcessMessageError::StorageError(error) => error.into(),
                _ => Error::Rejected,
            })?;
        let author = Identity::from_bytes(processed.credential().serialized_content());
        let sender = processed.sender().clone();
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(message) => {
                Ok(Incoming::Message(author, message.into_bytes()))
            }
            ProcessedMessageContent::StagedCommitMessage(commit) if !late => {
                let Sender::Member(index) = sender else {
                    return Err(Error::Rejected);
                };
                let before = read_roster(&group)?;
                let after = roster_after(&group, index, &commit)?;
                if !is_allowed(&before, &author, &after) {
                    return Err(Error::Rejected);
                }
                group
                    .merge_staged_commit(&self.provider, *commit)
                    .map_err(|_| Error::Crypto("apply change"))?;
                Ok(Incoming::Changed(author))
            }
            _ => Err(Error::Rejected),
        }
    }

    fn check_key_package(&self, bytes: &[u8]) -> Result<KeyPackage> {
        let version = ProtocolVersion::Mls10;
        let key_package = decode_key_package(bytes)?
            .validate_with_lifetime_policy(self.provider.crypto(), version, ANY_AGE)
            .map_err(|_| Error::Rejected)?;
        if key_package.ciphersuite() != CIPHERSUITE {
            return Err(Error::Rejected);
        }
        Ok(key_package)
    }
}

/// What the group becomes with a commit by the member at `author`. Fails if the commit
/// contains anything that Tacita does not use.
fn roster_after(group: &MlsGroup, author: LeafNodeIndex, commit: &StagedCommit) -> Result<Roster> {
    let mut leaves: Vec<(LeafNodeIndex, LeafNode)> = Vec::new();
    for member in group.members() {
        let leaf = group.public_group().leaf(member.index);
        leaves.push((member.index, leaf.ok_or(Error::Rejected)?.clone()));
    }
    let mut added = Vec::new();
    for queued in commit.queued_proposals() {
        match queued.proposal() {
            Proposal::Add(add) => added.push(read_leaf(add.key_package().leaf_node())?),
            Proposal::Remove(remove) => leaves.retain(|(index, _)| *index != remove.removed()),
            // Its effect is in the new context, read below.
            Proposal::GroupContextExtensions(_) => {}
            _ => return Err(Error::Rejected),
        }
    }
    let renewed = commit.update_path_leaf_node().ok_or(Error::Rejected)?;
    let mut members = Vec::new();
    for (index, leaf) in &leaves {
        // With another identity, `is_allowed` finds that the author has disappeared.
        let leaf = if *index == author { renewed } else { leaf };
        members.push(read_leaf(leaf)?);
    }
    members.append(&mut added);
    Ok(Roster {
        rules: Rules::from_context(commit.group_context())?,
        members,
    })
}

fn read_roster(group: &MlsGroup) -> Result<Roster> {
    let leaf = |member: openmls::prelude::Member| {
        let leaf = group.public_group().leaf(member.index);
        read_leaf(leaf.ok_or(Error::Rejected)?)
    };
    Ok(Roster {
        rules: Rules::from_extensions(group.extensions())?,
        members: group.members().map(leaf).collect::<Result<_>>()?,
    })
}

fn find(group: &MlsGroup, identity: &Identity) -> Option<LeafNodeIndex> {
    let mut members = group.members();
    let member = members.find(|member| member.signature_key == identity.as_bytes())?;
    Some(member.index)
}

fn read_leaf(leaf: &LeafNode) -> Result<Member> {
    let identity = leaf.signature_key().as_slice();
    // The credential repeats the key: anything else could be shown as a false identity.
    if leaf.credential().serialized_content() != identity
        || identity.len() != IDENTITY_LEN
        || !understands(leaf, RULES)
        || !understands(leaf, CARD)
    {
        return Err(Error::Rejected);
    }
    let card = leaf.extensions().unknown(CARD).ok_or(Error::Rejected)?;
    let member = Member {
        identity: Identity::from_bytes(identity),
        card: Card::from_bytes(&card.0)?,
    };
    // From here on whose device it is can be believed.
    if let Some(owner) = &member.card.owner {
        owner.check(&member.identity)?;
    }
    Ok(member)
}

/// Whether every member does.
fn all_understand(group: &MlsGroup, kind: u16) -> bool {
    group.members().all(|member| {
        let leaf = group.public_group().leaf(member.index);
        leaf.is_some_and(|leaf| understands(leaf, kind))
    })
}

fn understands(leaf: &LeafNode, kind: u16) -> bool {
    let extensions = leaf.capabilities().extensions();
    extensions.contains(&ExtensionType::Unknown(kind))
}

fn capabilities() -> Capabilities {
    let extensions = [RULES, CARD, OWNERS, TIMERS]
        .map(ExtensionType::Unknown)
        .to_vec();
    Capabilities::builder().extensions(extensions).build()
}

/// Makes MLS refuse anyone who would not understand the rules and the cards.
fn required() -> Extension {
    let extensions = [RULES, CARD].map(ExtensionType::Unknown);
    let required = RequiredCapabilitiesExtension::new(&extensions, &[], &[]);
    Extension::RequiredCapabilities(required)
}

impl Rules {
    fn to_extensions(&self) -> Result<Extensions<GroupContext>> {
        let count = u8::try_from(self.admins.len()).map_err(|_| Error::Rejected)?;
        let kind = match (self.pair, self.open) {
            (true, _) => PAIR,
            (false, open) => u8::from(open),
        };
        // Whoever does not know what it means has never seen a group with it.
        let mut bytes = match self.lasting {
            0 => vec![VERSION, kind, count],
            lasting => [&[TIMED, kind, count][..], &lasting.to_be_bytes()].concat(),
        };
        for admin in &self.admins {
            bytes.extend_from_slice(admin.as_bytes());
        }
        bytes.extend_from_slice(self.name.as_bytes());
        Extensions::from_vec(vec![
            required(),
            Extension::Unknown(RULES, UnknownExtension(bytes)),
        ])
        .map_err(|_| Error::Crypto("write group rules"))
    }

    fn from_context(context: &GroupContext) -> Result<Self> {
        Self::from_extensions(context.extensions())
    }

    fn from_extensions(extensions: &Extensions<GroupContext>) -> Result<Self> {
        // Others could change how MLS itself treats the group.
        if extensions.iter().count() != 2 || !extensions.iter().any(|e| *e == required()) {
            return Err(Error::Rejected);
        }
        let bytes = &extensions.unknown(RULES).ok_or(Error::Rejected)?.0;
        let (&[version, kind, count], rest) = bytes.split_first_chunk().ok_or(Error::Malformed)?;
        let (lasting, rest) = match version {
            VERSION => (0, rest),
            TIMED => {
                let (lasting, rest) = rest.split_first_chunk().ok_or(Error::Malformed)?;
                (u32::from_be_bytes(*lasting), rest)
            }
            _ => return Err(Error::Unsupported),
        };
        // There is only one way to write that they last for ever.
        if (version == TIMED && lasting == 0) || lasting > MAX_LASTING {
            return Err(Error::Rejected);
        }
        let (admins, name) = rest
            .split_at_checked(usize::from(count) * IDENTITY_LEN)
            .ok_or(Error::Malformed)?;
        Ok(Self {
            name: read_name(name)?,
            admins: admins
                .chunks(IDENTITY_LEN)
                .map(Identity::from_bytes)
                .collect(),
            open: match kind {
                0 | PAIR => false,
                1 => true,
                _ => return Err(Error::Malformed),
            },
            pair: kind == PAIR,
            lasting,
        })
    }
}

impl Card {
    fn to_extensions(&self) -> Result<Extensions<LeafNode>> {
        let mut bytes = vec![self.owner.as_ref().map_or(VERSION, |_| OWNED)];
        bytes.extend(self.destination.to_bytes());
        if let Some(owner) = &self.owner {
            bytes.extend_from_slice(owner.person.as_bytes());
            bytes.extend_from_slice(&owner.signature);
        }
        bytes.extend_from_slice(self.name.as_bytes());
        Extensions::single(Extension::Unknown(CARD, UnknownExtension(bytes)))
            .map_err(|_| Error::Crypto("write member card"))
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let (&version, rest) = bytes.split_first().ok_or(Error::Malformed)?;
        if !matches!(version, VERSION | OWNED) {
            return Err(Error::Unsupported);
        }
        let (destination, mut name) = Destination::read_from(rest)?;
        let mut owner = None;
        if version == OWNED {
            let split = name.split_first_chunk::<IDENTITY_LEN>();
            let (person, rest) = split.ok_or(Error::Malformed)?;
            let (signature, rest) = rest.split_first_chunk().ok_or(Error::Malformed)?;
            owner = Some(Owner {
                person: Identity::from_bytes(person),
                signature: *signature,
            });
            name = rest;
        }
        Ok(Self {
            name: read_name(name)?,
            destination,
            owner,
        })
    }
}

/// Only names that are already clean, so that everyone sees the same.
fn read_name(bytes: &[u8]) -> Result<String> {
    let name = std::str::from_utf8(bytes).map_err(|_| Error::Malformed)?;
    if clean_name(name) != name {
        return Err(Error::Rejected);
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use openmls::prelude::{BasicCredential, CredentialWithKey, MlsMessageOut, NewSignerBundle};
    use openmls_basic_credential::SignatureKeyPair;

    use super::*;
    use crate::store::{Store, Transaction};

    fn relay(host: &str) -> RelayAddress {
        RelayAddress::new([1; 32], host).unwrap()
    }

    fn card(name: &str) -> Card {
        let mailbox = Mailbox::new(&relay("relay.example")).unwrap();
        Card {
            name: name.into(),
            destination: mailbox.destination().unwrap(),
            owner: None,
        }
    }

    fn member(number: u8) -> Member {
        Member {
            identity: Identity::from_bytes(&[number; IDENTITY_LEN]),
            card: card("x"),
        }
    }

    #[test]
    fn each_can_do_only_what_the_rules_say() {
        let people: Vec<_> = (0..4).map(member).collect();
        let who = |n: usize| people[n].identity.clone();
        // 0 and 1 are administrators, 2 is not, 3 is outside.
        let before = Roster {
            rules: Rules {
                name: "Gita".into(),
                admins: vec![who(0), who(1)],
                open: false,
                pair: false,
                lasting: 0,
            },
            members: people[..3].to_vec(),
        };
        let check = |by: usize, change: &dyn Fn(&mut Roster)| {
            let mut after = before.clone();
            change(&mut after);
            is_allowed(&before, &who(by), &after)
        };
        let nothing = |_: &mut Roster| {};
        let add = |after: &mut Roster| after.members.push(people[3].clone());
        let rename = |after: &mut Roster| after.rules.name = "Mare".into();
        let open = |after: &mut Roster| after.rules.open = true;
        let appoint = |after: &mut Roster| after.rules.admins.push(who(2));
        let dismiss = |after: &mut Roster| after.rules.admins.retain(|a| *a != who(0));
        let remove = |after: &mut Roster| {
            after.members.retain(|m| m.identity != who(1));
            after.rules.admins.retain(|a| *a != who(1));
        };
        for by in 0..3 {
            assert!(check(by, &nothing));
            for change in [
                &add as &dyn Fn(&mut Roster),
                &rename,
                &open,
                &appoint,
                &dismiss,
            ] {
                assert_eq!(check(by, change), by < 2);
            }
            assert_eq!(check(by, &remove), by == 0);
        }
        // Not even an administrator, or the group would make no sense.
        let forbidden: [&dyn Fn(&mut Roster); 9] = [
            &|after| after.rules.admins.clear(),
            &|after| after.rules.admins.push(who(3)),
            &|after| after.rules.admins.push(who(1)),
            &|after| after.members.push(people[2].clone()),
            &|after| after.members.retain(|m| m.identity != who(1)),
            &|after| {
                after.members.retain(|m| m.identity != who(0));
                after.rules.admins.retain(|a| *a != who(0));
            },
            &|after| after.members[2].card.name = "Someone else".into(),
            &|after| after.members[0].card.destination = card("x").destination,
            &|after| {
                let elsewhere = Mailbox::new(&relay("evil.example")).unwrap();
                let mut spy = people[3].clone();
                spy.card.destination = elsewhere.destination().unwrap();
                after.members.push(spy);
            },
        ];
        for (number, change) in forbidden.into_iter().enumerate() {
            assert!(!check(0, change), "{number}");
        }
        assert!(!check(3, &nothing), "an outsider");
        assert!(check(2, &|after| after.members[2].card.name = "Me".into()));

        let mut open = before.clone();
        open.rules.open = true;
        let mut after = open.clone();
        after.members.push(people[3].clone());
        assert!(is_allowed(&open, &who(2), &after));
        after.rules.admins.push(who(3));
        assert!(!is_allowed(&open, &who(2), &after));
        // Removing someone who is not an administrator leaves the rules as they are.
        let mut larger = open.clone();
        larger.members.push(people[3].clone());
        assert!(!is_allowed(&larger, &who(2), &open));
        assert!(is_allowed(&larger, &who(0), &open));

        let full = MAX_MEMBERS - open.members.len();
        after = open.clone();
        after.members.extend((10..).take(full).map(member));
        assert!(is_allowed(&open, &who(0), &after));
        after.members.push(member(200));
        assert!(!is_allowed(&open, &who(0), &after), "too many");
    }

    /// The same person as `first`, with another device.
    fn second(number: u8, first: u8) -> Member {
        let mut device = member(number);
        device.card.owner = Some(Owner {
            person: Identity::from_bytes(&[first; IDENTITY_LEN]),
            signature: [0; SIGNATURE_LEN],
        });
        device
    }

    #[test]
    fn each_decides_only_about_their_own_devices() {
        // 0 is an administrator with a second device, 10. 1 has none, and 11 could be.
        let group = Roster {
            rules: Rules {
                name: "Gita".into(),
                admins: vec![member(0).identity],
                open: false,
                pair: false,
                lasting: 0,
            },
            members: vec![member(0), second(10, 0), member(1)],
        };
        assert_eq!(group.people().len(), 2);
        let check = |before: &Roster, by: u8, change: &dyn Fn(&mut Vec<Member>)| {
            let mut after = before.clone();
            change(&mut after.members);
            is_allowed(before, &Identity::from_bytes(&[by; IDENTITY_LEN]), &after)
        };
        let remove = |number: u8| {
            move |members: &mut Vec<Member>| {
                members.retain(|m| m.identity.as_bytes() != [number; IDENTITY_LEN]);
            }
        };
        let add = |new: Member| move |members: &mut Vec<Member>| members.push(new.clone());
        assert!(check(&group, 1, &add(second(11, 1))));
        assert!(!check(&group, 0, &add(second(11, 1))));
        assert!(!check(&group, 1, &add(second(12, 0))));
        // A second device can do what the first does, except removing devices.
        assert!(check(&group, 10, &add(second(12, 0))));
        assert!(check(&group, 10, &add(member(2))));
        assert!(check(&group, 10, &remove(1)));
        assert!(check(&group, 0, &remove(10)));
        assert!(!check(&group, 10, &remove(0)));
        assert!(!check(&group, 1, &remove(10)));
        // People go away whole.
        let mut larger = group.clone();
        larger.members.push(second(11, 1));
        assert!(!check(&larger, 0, &remove(11)) && !check(&larger, 0, &remove(1)));
        assert!(check(&larger, 0, &|members| members.truncate(2)));
        // A device cannot pass to someone else.
        assert!(!check(&group, 10, &|members| members[1] = second(10, 1)));
        let many = |members: &mut Vec<Member>| {
            members.extend((20..).take(MAX_DEVICES - 1).map(|n| second(n, 0)));
        };
        assert!(!check(&group, 0, &many));

        // Nobody can come between two people, nor can one put the other out.
        let mut pair = group;
        pair.rules.pair = true;
        assert!(check(&pair, 1, &add(second(11, 1))) && check(&pair, 0, &remove(10)));
        assert!(!check(&pair, 0, &add(member(2))) && !check(&pair, 0, &remove(1)));
        let mut after = pair.clone();
        after.rules.name = "Mare".into();
        assert!(!is_allowed(&pair, &member(0).identity, &after));
        pair.members.pop();
        assert!(check(&pair, 10, &add(member(1))));
    }

    #[test]
    fn a_device_belongs_to_someone_only_if_they_have_signed() {
        let work = |db: &Transaction| {
            let device = Device::open(db)?;
            let (person, other) = (device.identity(), member(1).identity);
            let owner = device.vouch_for(&other)?;
            assert_eq!(owner.check(&other), Ok(()));
            // Not for another device, not by another person, not for oneself.
            assert_eq!(owner.check(&member(2).identity), Err(Error::Rejected));
            assert_eq!(owner.check(&person), Err(Error::Rejected));
            let mut false_owner = owner.clone();
            false_owner.person = member(3).identity;
            assert_eq!(false_owner.check(&other), Err(Error::Rejected));

            // In a group nobody believes a card without that signature.
            let mut forged = card("Mallory");
            forged.owner = Some(Owner {
                person: member(3).identity,
                ..owner
            });
            let key_package = device.group_key_package(&forged)?;
            let read = device.read_group_key_package(&key_package);
            assert!(matches!(read, Err(Error::Rejected)));
            Ok(())
        };
        Store::in_memory().unwrap().transaction(work).unwrap();
    }

    /// Two members, both administrators or only the first.
    struct Pair {
        alice: Store,
        mallory: Store,
        group: ConversationId,
    }

    impl Pair {
        fn new(both: bool) -> Self {
            let mut alice = Store::in_memory().unwrap();
            let mut mallory = Store::in_memory().unwrap();
            let join = |db: &Transaction| {
                let device = Device::open(db)?;
                let key_package = device.group_key_package(&card("Mallory"))?;
                Ok((device.identity(), key_package))
            };
            let (second, key_package) = mallory.transaction(join).unwrap();
            let start = |db: &Transaction| {
                let device = Device::open(db)?;
                let group = device.create_group("Gita", &card("Alice"))?;
                let commit = device.propose(&group, &Change::Add(key_package))?.unwrap();
                device.apply(&group)?;
                Ok((group, device.identity(), commit.welcome.unwrap()))
            };
            let (group, first, welcome) = alice.transaction(start).unwrap();

            let other = ConversationId::from_bytes(vec![0; 16]);
            for (group, inviter) in [(&other, &first), (&group, &second)] {
                let join =
                    |db: &Transaction| Device::open(db)?.join_group(&welcome, group, inviter);
                assert_eq!(mallory.transaction(join), Err(Error::Rejected));
            }
            let join = |db: &Transaction| Device::open(db)?.join_group(&welcome, &group, &first);
            mallory.transaction(join).unwrap();

            let mut this = Self {
                alice,
                mallory,
                group,
            };
            if both {
                let change = Change::Admin(second, true);
                let commit = this.alice(|device, group| {
                    let commit = device.propose(group, &change)?.unwrap();
                    device.apply(group)?;
                    Ok(commit.commit)
                });
                let commit = commit.unwrap();
                let read = |db: &Transaction| {
                    Device::open(db)?
                        .read_from_group(&this.group, &commit)
                        .map(drop)
                };
                this.mallory.transaction(read).unwrap();
            }
            this
        }

        fn alice<T>(
            &mut self,
            work: impl FnOnce(&Device, &ConversationId) -> Result<T>,
        ) -> Result<T> {
            let group = &self.group;
            self.alice.transaction(|db| work(&Device::open(db)?, group))
        }

        /// Whether Alice accepts a commit that Mallory makes without asking the rules.
        fn accepts(&mut self, forge: impl FnOnce(&Device, &mut MlsGroup) -> MlsMessageOut) -> bool {
            let group = &self.group;
            let forge = |db: &Transaction| {
                let device = Device::open(db)?;
                let commit = forge(&device, &mut device.group(group)?);
                device.withdraw(group)?;
                let message = device.encrypt_to_group(group, b"still here")?;
                Ok((encode(&commit)?, message))
            };
            let (commit, message) = self.mallory.transaction(forge).unwrap();
            let before = self.alice(|device, group| device.roster(group));
            let result = self.alice(|device, group| device.read_from_group(group, &commit));
            let accepted = matches!(result, Ok(Incoming::Changed(_)));
            if !accepted {
                assert!(matches!(result, Err(Error::Rejected)));
                // Nothing has changed, and the two still understand each other.
                assert!(self.alice(|device, group| device.roster(group)) == before);
                let read = self.alice(|device, group| device.read_from_group(group, &message));
                assert!(matches!(read, Ok(Incoming::Message(_, text)) if text == b"still here"));
            }
            accepted
        }
    }

    type Builder<'a> = openmls::prelude::CommitBuilder<'a, openmls::prelude::Initial>;

    fn commit(
        device: &Device,
        group: &mut MlsGroup,
        change: impl FnOnce(Builder) -> Builder,
    ) -> MlsMessageOut {
        let builder = change(group.commit_builder());
        let builder = builder.load_psks(device.provider.storage()).unwrap();
        let (rand, crypto) = (device.provider.rand(), device.provider.crypto());
        let builder = builder.build(rand, crypto, &device.signer, |_| true);
        let bundle = builder.unwrap().stage_commit(&device.provider);
        bundle.unwrap().into_commit()
    }

    fn accomplice() -> KeyPackage {
        let work = |db: &Transaction| {
            let device = Device::open(db)?;
            device.check_key_package(&device.group_key_package(&card("Eve"))?)
        };
        Store::in_memory().unwrap().transaction(work).unwrap()
    }

    /// Someone who claims in the credential to be another member.
    #[test]
    fn a_group_waits_for_all_to_understand_that_messages_disappear() {
        let before = |db: &Transaction| {
            let device = Device::open(db)?;
            let old = [RULES, CARD, OWNERS].map(ExtensionType::Unknown).to_vec();
            let bundle = KeyPackage::builder()
                .leaf_node_capabilities(Capabilities::builder().extensions(old).build())
                .capabilities_policy(CapabilitiesPolicy::Widen)
                .leaf_node_extensions(card("Old").to_extensions()?)
                .build(
                    CIPHERSUITE,
                    &device.provider,
                    &device.signer,
                    device.credential(),
                );
            encode(&bundle.unwrap().key_package().clone().into())
        };
        let old = Store::in_memory().unwrap().transaction(before).unwrap();
        let mut pair = Pair::new(false);
        let done = pair.alice(|device, group| {
            assert!(device.knows_timers(group)? && !device.hides_skills(group)?);
            let try_to = |change| {
                let possible = device.propose(group, &change)?.is_some();
                match possible {
                    true => device.apply(group)?,
                    false => device.withdraw(group)?,
                }
                Ok::<_, Error>(possible)
            };
            // Whoever does not understand cannot enter a group that has it.
            assert!(try_to(Change::Lasting(60))?);
            assert!(!try_to(Change::Add(old.clone()))?);
            assert!(try_to(Change::Lasting(0))?);
            // And as long as they are there it cannot begin.
            assert!(try_to(Change::Add(old.clone()))?);
            assert!(!device.knows_timers(group)?);
            assert!(!try_to(Change::Lasting(60))?);
            Ok(device.roster(group)?.rules.lasting)
        });
        assert_eq!(done, Ok(0));
    }

    fn impostor(victim: &Identity) -> KeyPackage {
        let work = |db: &Transaction| {
            let device = Device::open(db)?;
            let claim = CredentialWithKey {
                credential: BasicCredential::new(victim.as_bytes().to_vec()).into(),
                signature_key: device.signer.public().into(),
            };
            let bundle = KeyPackage::builder()
                .leaf_node_capabilities(capabilities())
                .capabilities_policy(CapabilitiesPolicy::Widen)
                .leaf_node_extensions(card("Eve").to_extensions()?)
                .build(CIPHERSUITE, &device.provider, &device.signer, claim);
            let key_package = bundle.unwrap().key_package().clone();
            let read = device.read_group_key_package(&encode(&key_package.clone().into())?);
            assert!(matches!(read, Err(Error::Rejected)));
            Ok(key_package)
        };
        Store::in_memory().unwrap().transaction(work).unwrap()
    }

    fn rules(name: &str, admins: &[u8]) -> Extensions<GroupContext> {
        let rules = Rules {
            name: name.into(),
            admins: vec![Identity::from_bytes(admins)],
            open: false,
            pair: false,
            lasting: 0,
        };
        rules.to_extensions().unwrap()
    }

    #[test]
    fn a_modified_app_cannot_break_the_rules() {
        let mut pair = Pair::new(false);
        let renamed = pair.accepts(|device, group| {
            let rules = rules("Mia", device.signer.public());
            commit(device, group, |builder| {
                builder.propose_group_context_extensions(rules).unwrap()
            })
        });
        assert!(!renamed);
        let removed = pair.accepts(|device, group| {
            commit(device, group, |builder| {
                builder.propose_removals([LeafNodeIndex::new(0)])
            })
        });
        assert!(!removed);
        let added = pair.accepts(|device, group| {
            commit(device, group, |builder| {
                builder.force_self_update(true).propose_adds([accomplice()])
            })
        });
        assert!(!added);
        // The same steps, to show that those fail for the right reason.
        let renewed = pair.accepts(|device, group| {
            commit(device, group, |builder| builder.force_self_update(true))
        });
        assert!(renewed);
    }

    #[test]
    fn not_even_an_administrator_can_do_strange_things() {
        let mut pair = Pair::new(true);
        let without_new_keys = pair.accepts(|device, group| {
            commit(device, group, |builder| {
                builder
                    .force_self_update(false)
                    .propose_adds([accomplice()])
            })
        });
        assert!(!without_new_keys);
        let other_extensions = pair.accepts(|device, group| {
            let mut rules = rules("Gita", device.signer.public());
            rules.add(Extension::ExternalSenders(vec![])).unwrap();
            commit(device, group, |builder| {
                builder.propose_group_context_extensions(rules).unwrap()
            })
        });
        assert!(!other_extensions);
        let new_identity = pair.accepts(|device, group| {
            let signer = SignatureKeyPair::new(CIPHERSUITE.signature_algorithm()).unwrap();
            let new = NewSignerBundle {
                signer: &signer,
                credential_with_key: CredentialWithKey {
                    credential: BasicCredential::new(signer.to_public_vec()).into(),
                    signature_key: signer.public().into(),
                },
            };
            let nothing_else = LeafNodeParameters::default();
            let bundle = group.self_update_with_new_signer(
                &device.provider,
                &device.signer,
                new,
                nothing_else,
            );
            bundle.unwrap().into_commit()
        });
        assert!(!new_identity);
        let deceiving_name = pair.accepts(|device, group| {
            let card = card("Bob\u{202e}").to_extensions().unwrap();
            let parameters = LeafNodeParameters::builder().with_extensions(card);
            commit(device, group, |builder| {
                builder.leaf_node_parameters(parameters.build())
            })
        });
        assert!(!deceiving_name);
        let victim = pair.alice(|device, _| Ok(device.identity())).unwrap();
        let impersonated = pair.accepts(|device, group| {
            commit(device, group, |builder| {
                builder
                    .force_self_update(true)
                    .propose_adds([impostor(&victim)])
            })
        });
        assert!(!impersonated);
        let added = pair.accepts(|device, group| {
            commit(device, group, |builder| {
                builder.force_self_update(true).propose_adds([accomplice()])
            })
        });
        assert!(added);
    }

    #[test]
    fn a_message_of_another_group_is_not_kept_for_later() {
        let mut pair = Pair::new(false);
        let message = pair.alice(|device, _| {
            let other = device.create_group("Mare", &card("Alice"))?;
            for _ in 0..3 {
                device.propose(&other, &Change::Renew(None))?.unwrap();
                device.apply(&other)?;
            }
            device.encrypt_to_group(&other, b"hello")
        });
        let message = message.unwrap();
        let read = pair.alice(|device, group| device.read_from_group(group, &message));
        assert!(matches!(read, Err(Error::Rejected)));
    }

    #[test]
    fn changes_survive_the_database() {
        let who = member(1).identity;
        for change in [
            Change::Add(vec![1, 2]),
            Change::Remove(who.clone()),
            Change::Rename("Gita".into()),
            Change::Admin(who.clone(), true),
            Change::Admin(who, false),
            Change::Open(true),
            Change::Open(false),
            Change::Renew(None),
            Change::Renew(Some("Zoë".into())),
        ] {
            assert!(Change::decode(&change.encode()) == Ok(change));
        }
        assert!(Change::decode(&[]).is_err() && Change::decode(&[99]).is_err());
    }
}
