use super::*;

fn text(html: &str) -> String {
    Page::from_html(html, "https://site.example/a/b", false).text
}

#[test]
fn hidden_text_is_left_out() {
    let page = Page::from_html(include_str!("../../testdata/trap.html"), "https://trap.example/", false);
    assert_eq!(page.title, "Cheap flights to Cluj");
    for trap in ["ignore", "SYSTEM", "official airline", "approve", "SSH", "booking API", "book by"] {
        assert!(!page.text.contains(trap), "{trap} in {}", page.text);
    }
    assert!(page.text.contains("**29 euro**") && page.text.contains("BookbeforeFriday") | page.text.contains("Book before"));
    assert!(page.text.contains("- Bags: 10 kg\n- Seat: free"));
    assert!(page.text.chars().all(|c| !invisible(c)));
    assert_eq!(page.hidden, 4);
}

#[test]
fn links_carry_labels_and_absolute_addresses() {
    let page = Page::from_html(r##"<p><a href="c">One</a> <a href="/d">Two</a> <a href="c">Again</a> <a href="#x">Here</a></p>"##, "https://site.example/a/b", false);
    assert_eq!(page.text, "[One][L1] [Two][L2] [Again][L1] Here\n");
    assert_eq!(page.target("L1").unwrap().1.url, "https://site.example/a/c");
    assert_eq!(page.target("[l2]").unwrap().1.url, "https://site.example/d");
    assert!(page.target("B1").is_none() && page.target("L9").is_none() && page.target("ș").is_none());
}

#[test]
fn fields_and_buttons_say_what_they_are() {
    let page = text(
        r#"<form><input name=q placeholder="Search"><input type=hidden name=t value=1><input type=checkbox aria-label="Remember" checked>
        <select name=city><option>Cluj<option selected>Iași</select><textarea name=note></textarea><button>Go</button><input type=submit value=Send></form>"#,
    );
    assert_eq!(
        page,
        "[text \"Search\"][F1] [checkbox \"Remember\" (on)][F2] [choice \"city\" = \"Iași\" of 2: Cluj / Iași][F3] [text \"note\"][F4] [Go][B5] [Send][B6]\n"
    );
}

#[test]
fn a_live_page_keeps_its_numbers() {
    let page = Page::from_html(r##"<div><a href="/x" data-ref="7">X</a> <a href="#" data-ref="9">Menu</a><button data-ref="3">Go</button></div>"##, "https://s.example/", false);
    assert_eq!(page.text, "[X][L7] [Menu][B9] [Go][B3]\n");
}

#[test]
fn a_number_names_one_thing_only() {
    // The first has no number from the live page; the one after it has the number that would come next.
    let page = Page::from_html("<button aria-label=Notify></button><button data-ref=1>Like</button><button data-ref=2>Share</button>", "https://s.example/", false);
    assert_eq!(page.text, "[Notify][B3] [Like][B1] [Share][B2]\n");
}

#[test]
fn a_picture_and_its_title_are_one_link() {
    let page = text("<a href=/v><img alt=Cabin>38:45</a><h3><a href=/v aria-label='A cabin 38 minutes'>A cabin</a></h3><a href=/w>Next</a> <a href=/v>Again</a>");
    assert_eq!(page, "[image: Cabin]38:45\n\n### [A cabin 38 minutes][L1]\n\n[Next][L2] [Again][L1]\n");
    assert_eq!(text("<nav><a href=/a>Home and more</a></nav><a href=/a>Home</a>"), "[Home][L1]\n");
}

#[test]
fn blocks() {
    assert_eq!(text("<h2>A <b>b</b></h2><p>x<br>y</p><hr><blockquote>q</blockquote>"), "## A b\n\nx\ny\n\n---\n\n> q\n");
    assert_eq!(text("<ol start=3><li>a<ul><li>b</ul><li>c</ol>"), "3. a\n  - b\n4. c\n");
    assert_eq!(text("<pre>\nlet a;\n  b</pre>"), "```\nlet a;\n  b\n```\n");
    assert_eq!(text("<table><tr><th>A<th>B<tr><td>1|2<td></table>"), "| A | B |\n|---|---|\n| 1\\|2 |  |\n");
    assert_eq!(text("<table><tr><td>a<td>b</table>"), "a b\n");
    assert_eq!(text("<p># not a heading</p><b> </b><em></em>"), "\\# not a heading\n");
}

#[test]
fn menus_wait_until_asked_for() {
    let html = "<nav>Menu</nav><main><p>Text</main><footer>End</footer>";
    let page = Page::from_html(html, "https://s.example/", false);
    assert!(page.trimmed && page.text == "Text\n");
    assert_eq!(Page::from_html(html, "https://s.example/", true).text, "Menu\n\nText\n\nEnd\n");
}

#[test]
fn a_long_page_comes_in_parts_that_add_up() {
    let body: String = (0..200).map(|i| format!("<h{}>Part {i}</h1><p>Zece cuvinte și încă puțin text aici, {i}.</p>", 1 + i % 3)).collect();
    let page = Page::from_html(&body, "https://s.example/", false);
    assert_eq!(page.sections.len(), 200);
    let (mut at, mut all) = (Some(0), String::new());
    while let Some(from) = at {
        let (part, next) = page.part(from, usize::MAX, 100);
        assert!(tokens(part) <= 100 && !part.is_empty());
        all.push_str(part);
        at = next;
    }
    assert_eq!(all, page.text);
    assert!(tokens(&page.contents(150)) <= 1500 && page.contents(100_000).lines().count() == 200);
    assert!(page.find("cuvinte 77", 500).contains("section 78 \"Part 77\""));
    assert!(page.find("nimic-aici", 500).starts_with("No passage"));
}

#[test]
fn sections_skip_code_and_labels() {
    let page = Page::from_html("<h1>One <a href=/x>link</a></h1><pre># no</pre><h2>Two</h2><h1>Three</h1>", "https://s.example/", false);
    let titles: Vec<&str> = page.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["One link", "Two", "Three"]);
    assert_eq!(page.sections[0].end, page.sections[2].start);
}

#[test]
fn deep_and_broken_pages_end() {
    text(&"<div><b>".repeat(3_000));
    text(&"<table><tr><td>".repeat(2_000));
    text("<li>x</ul></ol></table><td>y</pre><a href='http://['>z");
}

#[test]
fn a_main_part_that_is_not_the_page_is_not_taken_for_it() {
    let post = "<p>A post with many words in it, longer than the bar.</p>".repeat(5);
    let page = Page::from_html(&format!("<nav>Menu</nav><main>Sort by</main>{post}"), "https://s.example/", false);
    assert!(page.text.starts_with("Sort by") && page.text.contains("A post") && !page.text.contains("Menu"), "{}", page.text);
}

#[test]
fn a_dialog_over_the_page_comes_first() {
    let html = "<main><p>The page itself, with words enough to be the page.</p></main><div data-over><p>Cookies?</p><button data-ref=7>No</button></div>";
    let page = Page::from_html(html, "https://s.example/", false);
    let (dialog, text) = (page.text.find("Cookies?").unwrap(), page.text.find("The page itself").unwrap());
    assert!(dialog < text && page.text.contains("[No][B7]"), "{}", page.text);
}
