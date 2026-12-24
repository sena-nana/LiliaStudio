/// 一处文字，以及它引用的对象。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Term<'a> {
    pub text: &'a str,
    pub link: Option<&'a str>,
}

impl Term<'_> {
    /// 两边都有引用时比较对象，否则比较文字。
    fn same(&self, other: &Self) -> bool {
        match (self.link, other.link) {
            (Some(left), Some(right)) => left == right,
            _ => same(self.text, other.text),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        blank(self.text) || blank(other.text) || self.same(other)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact<'a> {
    pub subject: Term<'a>,
    pub predicate: &'a str,
    pub object: Term<'a>,
    pub scope_time: &'a str,
    pub scope_location: Term<'a>,
    /// 起止事件在时间线上的位置，空表示不限。
    pub range: (Option<usize>, Option<usize>),
}

impl Fact<'_> {
    /// 同一主语和谓语在重叠范围内给出不同宾语；空范围表示全局，没写完的不算。
    pub fn contradicts(&self, other: &Self) -> bool {
        self.complete()
            && other.complete()
            && self.subject.same(&other.subject)
            && same(self.predicate, other.predicate)
            && !self.object.same(&other.object)
            && (blank(self.scope_time)
                || blank(other.scope_time)
                || same(self.scope_time, other.scope_time))
            && self.scope_location.overlaps(&other.scope_location)
            && self.starts_before_end_of(other)
            && other.starts_before_end_of(self)
    }

    fn starts_before_end_of(&self, other: &Self) -> bool {
        self.range
            .0
            .zip(other.range.1)
            .is_none_or(|(start, end)| start < end)
    }

    fn complete(&self) -> bool {
        ![self.subject.text, self.predicate, self.object.text]
            .into_iter()
            .any(blank)
    }
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn same(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}
