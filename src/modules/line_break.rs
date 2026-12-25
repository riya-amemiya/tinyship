use crate::context::Context;
use crate::modules::Verdict;
use crate::segment::Segment;

pub fn detect(_ctx: &Context) -> Verdict {
    Verdict::Ready
}

pub fn render(_ctx: &Context) -> Option<Vec<Segment>> {
    Some(vec![Segment::LineBreak])
}

#[cfg(test)]
mod tests {
    use crate::testing::ModuleRenderer;

    #[test]
    fn renders_a_newline() {
        assert_eq!(
            ModuleRenderer::new("line_break").collect(),
            Some("\n".to_owned())
        );
    }
}
