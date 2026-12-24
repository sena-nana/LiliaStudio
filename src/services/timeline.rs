//! 事件的先后、带来的变化，以及截至某个事件时各个对象的样子。推算只读取快照，界面和检查共用。

use std::collections::HashMap;

use rusqlite::Connection;

use crate::domain::{
    event::{Event, EventRepository},
    relation::{EntityRef, EventSpan},
    state_change::{ChangeKind, StateChange, StateChangeRepository},
};

use super::{
    history::{edit_object, edit_reversibly, ObjectContent, ObjectEdit},
    library::LibraryProjectSnapshot,
};

/// 写成这些字的状况视为死亡；“假死”“据说去世”不算。
const DEATHS: [&str; 8] = [
    "去世", "死亡", "身亡", "死去", "阵亡", "牺牲", "病逝", "遇害",
];

/// 一条变化和带来它的事件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Happening<'a> {
    pub event: &'a Event,
    pub change: &'a StateChange,
}

/// 一个对象在某个时候的样子，每一项都能找到来源。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State<'a> {
    pub roles: Vec<Happening<'a>>,
    pub condition: Option<Happening<'a>>,
    pub place: Option<Happening<'a>>,
    pub learned: Vec<Happening<'a>>,
    pub belongings: Vec<Happening<'a>>,
    pub traits: Vec<Happening<'a>>,
}

pub struct Timeline<'a> {
    snapshot: &'a LibraryProjectSnapshot,
    ordered: Vec<&'a Event>,
    positions: HashMap<&'a str, usize>,
}

impl<'a> Timeline<'a> {
    pub fn new(snapshot: &'a LibraryProjectSnapshot) -> Self {
        let mut ordered: Vec<_> = snapshot
            .events
            .iter()
            .filter(|event| !event.undated)
            .collect();
        ordered.sort_by(|left, right| order(left).cmp(&order(right)));
        let positions = ordered
            .iter()
            .enumerate()
            .map(|(position, event)| (event.id.as_str(), position))
            .collect();
        Self {
            snapshot,
            ordered,
            positions,
        }
    }

    /// 排进先后的事件，从早到晚。
    pub fn events(&self) -> &[&'a Event] {
        &self.ordered
    }

    /// 还没排时间或已删除的事件没有位置。
    pub fn position(&self, event_id: &str) -> Option<usize> {
        self.positions.get(event_id).copied()
    }

    /// 事件在 `as_of` 时是否已经发生；`as_of` 为空表示看到最后。
    pub fn has_happened(&self, event_id: &str, as_of: Option<&str>) -> bool {
        self.position(event_id)
            .is_some_and(|position| position <= self.limit(as_of))
    }

    /// 起止事件没有位置时按不限处理。结束的事件发生后就不再成立。
    pub fn holds(&self, span: &EventSpan, as_of: Option<&str>) -> bool {
        let (start, end) = self.range(span);
        let limit = self.limit(as_of);
        start.is_none_or(|start| start <= limit) && end.is_none_or(|end| end > limit)
    }

    pub fn range(&self, span: &EventSpan) -> (Option<usize>, Option<usize>) {
        let position = |id: &Option<String>| self.position(id.as_deref()?);
        (position(&span.start_event_id), position(&span.end_event_id))
    }

    /// 对象到 `as_of` 为止经历的变化，从早到晚。
    pub fn changes(&self, entity: &EntityRef, as_of: Option<&str>) -> Vec<Happening<'a>> {
        let limit = self.limit(as_of);
        let mut changes: Vec<_> = self
            .snapshot
            .changes
            .iter()
            .filter(|change| change.entity == *entity)
            .filter_map(|change| Some((self.position(&change.event_id)?, change)))
            .filter(|(position, _)| *position <= limit)
            .collect();
        changes.sort_by_key(|(position, _)| *position);
        changes
            .into_iter()
            .map(|(position, change)| Happening {
                event: self.ordered[position],
                change,
            })
            .collect()
    }

    pub fn state(&self, entity: &EntityRef, as_of: Option<&str>) -> State<'a> {
        let mut state = State::default();
        for happening in self.changes(entity, as_of) {
            state.apply(happening);
        }
        state
    }

    fn limit(&self, as_of: Option<&str>) -> usize {
        as_of
            .and_then(|event| self.position(event))
            .unwrap_or(usize::MAX)
    }
}

impl<'a> State<'a> {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn is_dead(&self) -> bool {
        self.condition
            .is_some_and(|happening| DEATHS.contains(&happening.change.value.trim()))
    }

    /// 身份、状况、所在，按读成一句话的顺序。
    pub fn summary(&self) -> Vec<(String, Happening<'a>)> {
        let roles = self
            .roles
            .iter()
            .map(|happening| (role(happening.change), *happening));
        let condition = self
            .condition
            .map(|happening| (happening.change.value.trim().into(), happening));
        let place = self
            .place
            .map(|happening| (format!("在{}", happening.change.value.trim()), happening));
        roles.chain(condition).chain(place).collect()
    }

    fn apply(&mut self, happening: Happening<'a>) {
        let change = happening.change;
        match change.kind {
            ChangeKind::Place => self.place = Some(happening),
            ChangeKind::Condition => self.condition = Some(happening),
            ChangeKind::Learned => self.learned.push(happening),
            ChangeKind::Gained => self.belongings.push(happening),
            ChangeKind::Lost => {
                self.belongings
                    .retain(|held| match (&held.change.target, &change.target) {
                        (Some(held), Some(lost)) => held != lost,
                        _ => held.change.value.trim() != change.value.trim(),
                    })
            }
            ChangeKind::Role => {
                self.roles
                    .retain(|held| held.change.key.trim() != change.key.trim());
                if !change.value.trim().is_empty() {
                    self.roles.push(happening);
                }
            }
            ChangeKind::Trait => {
                self.traits
                    .retain(|held| held.change.key.trim() != change.key.trim());
                self.traits.push(happening);
            }
        }
    }
}

fn role(change: &StateChange) -> String {
    let (group, title) = (change.key.trim(), change.value.trim());
    if group.is_empty() {
        title.into()
    } else {
        format!("{group}的{title}")
    }
}

/// 一条变化写成的话，不带主语。
pub fn sentence(change: &StateChange) -> String {
    let (key, value) = (change.key.trim(), change.value.trim());
    let happened = match change.kind {
        ChangeKind::Place => format!("去了{value}"),
        ChangeKind::Role if !value.is_empty() => format!("成为{}", role(change)),
        ChangeKind::Role => format!("不再属于{key}"),
        ChangeKind::Condition => value.into(),
        ChangeKind::Learned => format!("得知{value}"),
        ChangeKind::Gained => format!("得到{value}"),
        ChangeKind::Lost => format!("失去{value}"),
        ChangeKind::Trait if value.is_empty() => format!("{key}有变化"),
        ChangeKind::Trait => format!("{key}：{value}"),
    };
    match change.note.trim().trim_end_matches('。') {
        "" => happened,
        note => format!("{happened}，{note}"),
    }
}

/// 带主语的一句话。
pub fn describe(change: &StateChange, name: &str) -> String {
    let own = change.kind == ChangeKind::Trait && !change.key.starts_with('对');
    format!("{name}{}{}", if own { "的" } else { "" }, sentence(change))
}

fn order(event: &Event) -> (i64, &str, &str) {
    (event.sort_key, &event.created_at, &event.id)
}

/// 事件在时间线上的位置。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Slot {
    Before(String),
    Last,
    /// 移出先后，放回“还没排时间”。
    Undated,
}

/// 只改动挪不开的事件，其余保持原来的顺序数字。
pub fn arrange_event(connection: &Connection, id: &str, slot: &Slot) -> rusqlite::Result<()> {
    let events = EventRepository::new(connection);
    let moved = events
        .get(id)?
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let entity = event_ref(id);
    if *slot == Slot::Undated {
        edit_object(connection, &entity, |content| {
            place(content, moved.sort_key, true)
        })?;
        return Ok(());
    }
    let mut others: Vec<_> = events
        .list_active(&moved.project_id)?
        .into_iter()
        .filter(|event| !event.undated && event.id != id)
        .collect();
    others.sort_by(|left, right| order(left).cmp(&order(right)));
    let index = match slot {
        Slot::Before(next) => others
            .iter()
            .position(|event| event.id == *next)
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?,
        _ => others.len(),
    };
    let previous = index.checked_sub(1).map(|index| others[index].sort_key);
    let next = others.get(index).map(|event| event.sort_key);
    let key = match (previous, next) {
        (Some(previous), _) => previous + 1,
        (None, Some(next)) => next - 1,
        (None, None) => moved.sort_key,
    };
    edit_object(connection, &entity, |content| place(content, key, false))?;
    let mut taken = key;
    for event in &others[index..] {
        if event.sort_key > taken {
            break;
        }
        taken += 1;
        events.set_order(&event.id, taken)?;
    }
    Ok(())
}

fn place(content: &mut ObjectContent, sort_key: i64, undated: bool) -> bool {
    let ObjectContent::Event(event, ..) = content else {
        return false;
    };
    let changed = (event.sort_key, event.undated) != (sort_key, undated);
    (event.sort_key, event.undated) = (sort_key, undated);
    changed
}

pub fn save_change(connection: &Connection, change: StateChange) -> rusqlite::Result<()> {
    let previous = StateChangeRepository::new(connection).event_of(&change.id)?;
    if previous.is_some_and(|event| event != change.event_id) {
        remove_change(connection, &change.id)?;
    }
    edit_object(connection, &event_ref(&change.event_id), |content| {
        let ObjectContent::Event(_, _, changes) = content else {
            return false;
        };
        match changes
            .iter_mut()
            .find(|kept| !change.id.is_empty() && kept.id == change.id)
        {
            Some(kept) => *kept = change.clone(),
            None => changes.push(change.clone()),
        }
        true
    })?;
    Ok(())
}

pub fn remove_change(connection: &Connection, id: &str) -> rusqlite::Result<Option<ObjectEdit>> {
    let Some(event) = StateChangeRepository::new(connection).event_of(id)? else {
        return Ok(None);
    };
    edit_reversibly(connection, &event_ref(&event), |snapshot| {
        if let ObjectContent::Event(_, _, changes) = &mut snapshot.content {
            changes.retain(|change| change.id != id);
        }
    })
}

fn event_ref(id: &str) -> EntityRef {
    EntityRef {
        entity_type: "event".into(),
        entity_id: id.into(),
    }
}
