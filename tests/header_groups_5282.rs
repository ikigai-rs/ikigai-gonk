//! Rendering of the grouped header independently of any browser script.
use ikigai_gonk::render::{element, envelope, render, wrap};

#[test]
fn groups_render_as_named_lists_and_the_notice_follows_them() {
    let work = wrap(
        "nav-group",
        &[("name", "work")],
        &element(
            "dashboard-link",
            &[
                ("href", "/dashboard"),
                ("label", "Dashboard"),
                ("current", "true"),
            ],
            "",
        ),
    );
    let tools = wrap(
        "nav-group",
        &[("name", "tool")],
        &element(
            "sparql-link",
            &[("href", "/sparql"), ("label", "SPARQL")],
            "",
        ),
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

#[test]
fn each_header_page_marks_its_own_link_current() {
    for (view, key, path) in [
        ("browse", "browse", "/browse"),
        ("roots", "browse", "/browse"),
        ("harness", "harness-link", "/harness"),
        ("queue", "queue", "/queue"),
        ("layers", "layers-link", "/layers"),
        ("onboard", "onboard-link", "/onboard"),
        ("sparql", "sparql-link", "/sparql"),
        ("toolbox", "toolbox-link", "/toolbox"),
    ] {
        let group = wrap(
            "nav-group",
            &[("name", "work")],
            &element(key, &[("href", path), ("label", view)], ""),
        );
        let html = render(
            &envelope("page", &[("view", view), ("full", "true")], &group),
            true,
        )
        .unwrap()
        .replace('\'', "\"");
        assert!(
            html.contains(&format!(
                "aria-current=\"page\" class=\"navlink\" href=\"{path}\""
            )),
            "{view}: {html}"
        );
    }
}
