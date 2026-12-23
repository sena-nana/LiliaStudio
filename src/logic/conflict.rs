#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub id: String,
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub scope_time: String,
    pub scope_location: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicConflict {
    pub fact_ids: [String; 2],
    pub message: String,
    /// 至少一条规则没有限定时间或地点。
    pub scope_unbounded: bool,
}

/// 同一主语和谓词在重叠范围内给出不同宾语即视为冲突；空范围表示全局。
pub fn detect_conflicts(facts: &[Fact]) -> Vec<LogicConflict> {
    let mut conflicts = Vec::new();
    for (index, left) in facts.iter().enumerate() {
        for right in &facts[index + 1..] {
            if same(&left.subject, &right.subject)
                && same(&left.predicate, &right.predicate)
                && !same(&left.object, &right.object)
                && overlaps(&left.scope_time, &right.scope_time)
                && overlaps(&left.scope_location, &right.scope_location)
            {
                conflicts.push(LogicConflict {
                    fact_ids: [left.id.clone(), right.id.clone()],
                    message: format!(
                        "「{} {}」同时被定义为「{}」和「{}」",
                        left.subject.trim(),
                        left.predicate.trim(),
                        left.object.trim(),
                        right.object.trim()
                    ),
                    scope_unbounded: [left, right].iter().any(|fact| {
                        fact.scope_time.trim().is_empty() || fact.scope_location.trim().is_empty()
                    }),
                });
            }
        }
    }
    conflicts
}

fn same(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

fn overlaps(left: &str, right: &str) -> bool {
    left.trim().is_empty() || right.trim().is_empty() || same(left, right)
}
