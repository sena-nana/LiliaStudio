use super::conflict::LogicConflict;

pub fn suggest_repairs(conflict: &LogicConflict) -> Vec<String> {
    let mut suggestions = vec!["修改其中一条规则，使两者结论一致。".to_string()];
    if conflict.scope_unbounded {
        suggestions.push("为规则补充时间或地点范围，把其中一条收窄为例外。".into());
    } else {
        suggestions.push("拆分重叠的时间或地点范围，让两条规则各自成立。".into());
    }
    suggestions
}
