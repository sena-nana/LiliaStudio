//! 首次使用时可一键创建的示例项目，数据覆盖四类对象、关系、成长和一处规则冲突。

use rusqlite::{params, Connection};

use crate::{
    domain::{
        axiom::{AxiomDraft, AxiomRepository},
        character::{CharacterDraft, CharacterRepository},
        character_trait_delta::CharacterTraitDeltaRecordDraft,
        entry::{EntryDraft, EntryRepository},
        entry_rich_text::{entry_rich_text_to_plain_text, mention_node},
        event::{EventDraft, EventParticipantDraft, EventRepository},
        project::{Project, ProjectDraft, ProjectRepository},
        relation::{EntityRef, RelationDraft, RelationRepository},
    },
    services::{
        character_growth::create_trait_delta_record,
        references::{set_link, sync_mentions},
    },
};

pub fn create_sample_project(connection: &Connection) -> rusqlite::Result<Project> {
    let project = ProjectRepository::new(connection).create(ProjectDraft {
        name: "北境纪事".into(),
        description: "示例项目：冻原边境的守夜人与失窃的月光金属。".into(),
    })?;
    let sample = Sample {
        connection,
        project_id: &project.id,
    };

    let metal = sample.entry(
        "物品",
        "月光金属",
        "只在满月下显形的发光矿石",
        "守夜人的灯塔和城墙护符都依赖月光金属。矿脉位于北方城墙以西，由守夜人看管。",
        &["矿物", "北境"],
    )?;
    let wall = sample.entry(
        "地点",
        "北方城墙",
        "抵御冻原风暴的古城墙",
        "第一纪修建，城墙护符每十年需要重新灌注一次月光金属。",
        &["建筑", "北境"],
    )?;
    let guild = sample.entry(
        "组织",
        "银港商会",
        "垄断北境粮食海运的商会",
        "冬季港口封冻三个月，商会在封冻前囤粮抬价。",
        &["商业"],
    )?;

    let erin = sample.character(CharacterSeed {
        name: "艾琳",
        alias: "守夜人队长",
        summary: "北方城墙最年轻的守夜人队长。",
        goals: "查明月光金属失窃的真相",
        motivations: "父亲死于城墙护符失效的那一夜",
        fears: "冻原风暴再次越过城墙",
        faction: "守夜人",
    })?;
    let ron = sample.character(CharacterSeed {
        name: "罗恩",
        alias: "老灯塔",
        summary: "退役的守夜人，艾琳的老师。",
        goals: "保守护符配方的秘密",
        motivations: "偿还当年隐瞒矿脉枯竭的过错",
        fears: "艾琳发现真相",
        faction: "守夜人",
    })?;
    let sela = sample.character(CharacterSeed {
        name: "塞拉",
        alias: "",
        summary: "银港商会派驻北境的账房。",
        goals: "",
        motivations: "",
        fears: "",
        faction: "银港商会",
    })?;

    let theft = sample.event(
        EventSeed {
            title: "矿脉失窃",
            description: "城墙以西的矿脉一夜之间被搬空，守军没有听到任何动静。",
            time_label: "第三纪 213 年秋",
            sort_key: 213,
            location: "北方城墙",
            importance: 4,
            outcome: "艾琳受命追查，罗恩拒绝作证。",
        },
        &[(&erin, "调查者"), (&ron, "证人")],
    )?;
    let famine = sample.event(
        EventSeed {
            title: "饥荒之夜",
            description: "港口封冻后粮仓见底，城墙居民冲击商会仓库。",
            time_label: "第三纪 214 年冬",
            sort_key: 214,
            location: "银港",
            importance: 5,
            outcome: "守军改行配给制，商会让出一成存粮。",
        },
        &[(&erin, "指挥官"), (&sela, "谈判代表")],
    )?;

    let ward = sample.axiom(
        "城墙护符",
        "依赖",
        "月光金属",
        "城墙护符必须用月光金属灌注才能生效。",
    )?;
    for (subject, predicate, object, language) in [
        (
            "银港",
            "冬季状态",
            "封冻三个月",
            "银港每年冬季封冻三个月，期间没有海运。",
        ),
        ("银港", "冬季状态", "全年通航", "商会账册记载银港全年通航。"),
    ] {
        sample.axiom(subject, predicate, object, language)?;
    }

    for (source, target, relation_type, description) in [
        (&ron, &erin, "师徒", "罗恩教会艾琳读懂护符。"),
        (&erin, &wall, "驻守", ""),
        (&sela, &guild, "隶属", "负责北境粮账。"),
        (&metal, &wall, "支撑", "护符的灌注材料。"),
        (&theft, &famine, "导致", "失窃使护符减弱，风暴提前封港。"),
    ] {
        sample.relation(source, target, relation_type, description)?;
    }

    for (character, event, trait_name, delta, reason) in [
        (&erin, &theft, "责任感", 0.3, "独自承担失窃的追责。"),
        (&erin, &famine, "责任感", 0.4, "顶住压力推行配给制。"),
        (&erin, &famine, "对商会的信任", -0.5, "目睹商会囤粮。"),
    ] {
        create_trait_delta_record(
            connection,
            CharacterTraitDeltaRecordDraft {
                project_id: project.id.clone(),
                character_id: character.entity_id.clone(),
                source_event_id: event.entity_id.clone(),
                trait_name: trait_name.into(),
                delta,
                reason: reason.into(),
            },
        )?;
    }
    for (source, field, target) in [
        (&sela, "faction", &guild),
        (&theft, "location", &wall),
        (&ward, "object", &metal),
    ] {
        set_link(connection, &project.id, source, field, Some(target))?;
    }
    sample.mention(&metal, &wall, "北方城墙")?;
    sample.mention(&wall, &metal, "月光金属")?;

    Ok(project)
}

struct Sample<'a> {
    connection: &'a Connection,
    project_id: &'a str,
}

struct CharacterSeed {
    name: &'static str,
    alias: &'static str,
    summary: &'static str,
    goals: &'static str,
    motivations: &'static str,
    fears: &'static str,
    faction: &'static str,
}

struct EventSeed {
    title: &'static str,
    description: &'static str,
    time_label: &'static str,
    sort_key: i64,
    location: &'static str,
    importance: i64,
    outcome: &'static str,
}

fn entity(entity_type: &str, entity_id: String) -> EntityRef {
    EntityRef {
        entity_type: entity_type.into(),
        entity_id,
    }
}

impl Sample<'_> {
    /// 把正文里第一次出现的名称换成引用。
    fn mention(&self, source: &EntityRef, target: &EntityRef, name: &str) -> rusqlite::Result<()> {
        let entries = EntryRepository::new(self.connection);
        let entry = entries
            .get(&source.entity_id)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        let text = entry_rich_text_to_plain_text(&entry.body);
        if let Some((before, after)) = text.split_once(name) {
            let body = serde_json::json!({ "type": "doc", "content": [{
                "type": "paragraph",
                "content": [
                    { "type": "text", "text": before },
                    mention_node(target, name),
                    { "type": "text", "text": after }
                ]
            }]});
            self.connection.execute(
                "UPDATE entries SET body = ?2 WHERE id = ?1",
                params![entry.id, body.to_string()],
            )?;
        }
        sync_mentions(self.connection, source)
    }

    fn entry(
        &self,
        entry_type: &str,
        title: &str,
        summary: &str,
        body: &str,
        tags: &[&str],
    ) -> rusqlite::Result<EntityRef> {
        let entry = EntryRepository::new(self.connection).create(EntryDraft {
            project_id: self.project_id.into(),
            entry_type: entry_type.into(),
            title: title.into(),
            summary: summary.into(),
            body: body.into(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
            status: "draft".into(),
        })?;
        Ok(entity("entry", entry.id))
    }

    fn character(&self, seed: CharacterSeed) -> rusqlite::Result<EntityRef> {
        let character = CharacterRepository::new(self.connection).create(CharacterDraft {
            project_id: self.project_id.into(),
            name: seed.name.into(),
            aliases: match seed.alias {
                "" => vec![],
                alias => vec![alias.into()],
            },
            summary: seed.summary.into(),
            appearance: String::new(),
            goals: seed.goals.into(),
            motivations: seed.motivations.into(),
            fears: seed.fears.into(),
            faction: seed.faction.into(),
            tags: vec![],
        })?;
        Ok(entity("character", character.id))
    }

    fn event(
        &self,
        seed: EventSeed,
        participants: &[(&EntityRef, &str)],
    ) -> rusqlite::Result<EntityRef> {
        let event = EventRepository::new(self.connection).create(
            EventDraft {
                project_id: self.project_id.into(),
                title: seed.title.into(),
                description: seed.description.into(),
                time_label: seed.time_label.into(),
                sort_key: seed.sort_key,
                start_label: String::new(),
                end_label: String::new(),
                location: seed.location.into(),
                importance: seed.importance,
                outcome: seed.outcome.into(),
                tags: vec![],
            },
            participants
                .iter()
                .map(|(participant, role)| EventParticipantDraft {
                    entity_type: participant.entity_type.clone(),
                    entity_id: participant.entity_id.clone(),
                    role: (*role).into(),
                })
                .collect(),
        )?;
        Ok(entity("event", event.id))
    }

    fn axiom(
        &self,
        subject: &str,
        predicate: &str,
        object: &str,
        language: &str,
    ) -> rusqlite::Result<EntityRef> {
        AxiomRepository::new(self.connection)
            .create(AxiomDraft {
                project_id: self.project_id.into(),
                subject: subject.into(),
                predicate: predicate.into(),
                object: object.into(),
                scope_time: String::new(),
                scope_location: String::new(),
                certainty: 1.0,
                source_entity_type: None,
                source_entity_id: None,
                natural_language: language.into(),
                tags: vec![],
            })
            .map(|axiom| entity("axiom", axiom.id))
    }

    fn relation(
        &self,
        source: &EntityRef,
        target: &EntityRef,
        relation_type: &str,
        description: &str,
    ) -> rusqlite::Result<()> {
        RelationRepository::new(self.connection)
            .create(RelationDraft {
                project_id: self.project_id.into(),
                source: source.clone(),
                target: target.clone(),
                relation_type: relation_type.into(),
                description: description.into(),
                confidence: 1.0,
                directed: true,
            })
            .map(drop)
    }
}
