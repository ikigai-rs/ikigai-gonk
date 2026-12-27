//! Rendering of the grouped header independently of any browser script.
use ikigai_gonk::render::{element, envelope, render, wrap};

#[test]
fn groups_render_as_named_lists_and_the_notice_follows_them() {
    let work = wrap(
        "nav-group",
        &[("name", "work")],
        &element(
            "dashboard-link",
            &[("href", "/dashboard"), ("current", "true")],
            "",
        ),
    );
    let tools = wrap(
        "nav-group",
        &[("name", "tool")],
        &element("sparql-link", &[("href", "/sparql")], ""),
    );
    let notice = element(
        "withheld",
        &[
            ("signed-out", "Some sections are hidden until you sign in."),
            (
                "signed-in",
                "Some sections are hidden: your grant does not include them.",
            ),
        ],
        "",
    );
    let html = render(
        &envelope(
            "page",
            &[("view", "dashboard"), ("full", "true")],
            &(work + &tools + &notice),
        ),
        true,
    )
    .unwrap();
    let html = html.replace('\'', "\"");
    assert!(html.contains("aria-label=\"Pages\""), "{html}");
    assert!(html.contains("data-group=\"work\""), "{html}");
    assert!(html.contains("data-group=\"tool\""), "{html}");
    assert!(!html.contains("data-group=\"outside\""), "{html}");
    assert!(
        html.contains("aria-labelledby=\"nav-group-work\""),
        "{html}"
    );
    assert!(
        html.contains("aria-current=\"page\" class=\"navlink\" href=\"/dashboard\""),
        "{html}"
    );
    assert!(html.find("data-group=\"work\"") < html.find("data-group=\"tool\""));
    assert!(html.find("data-group=\"tool\"") < html.find("data-withheld-notice"));
}
