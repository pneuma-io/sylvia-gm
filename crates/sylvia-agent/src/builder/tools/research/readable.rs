//! A web page's readable article as Markdown, for Builder's `web_fetch` (#722).
//!
//! The article is the page's main content: a MediaWiki article's parser output (Fandom and most
//! fan wikis, Wikipedia), else `<article>`, `<main>` or the `main` role, else the body. Inside
//! it, navigation, scripts, styles, forms, edit links, footnote markers, navigation boxes and
//! hidden elements are dropped. Headings, paragraphs, lists, tables, quotes and preformatted
//! text keep their shape; links keep their address, made absolute; images are left out.
//! Fandom's portable infoboxes become `label: value` lines.

use scraper::node::Node;
use scraper::{ElementRef, Html, Selector};
use url::Url;

/// A page's title and readable Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readable {
    pub title: String,
    pub markdown: String,
}

const ROOTS: [&str; 8] = [
    ".mw-parser-output",
    "#mw-content-text",
    "article",
    "main",
    "[role=main]",
    "#content",
    "#main-content",
    "body",
];

const TITLES: [&str; 4] = ["h1#firstHeading", "h1.page-header__title", "h1", "title"];

/// Elements never read.
const SKIPPED_ELEMENTS: [&str; 19] = [
    "script", "style", "noscript", "template", "svg", "canvas", "iframe", "object", "embed", "form",
    "button", "input", "select", "textarea", "nav", "footer", "img", "picture", "video",
];

/// Classes and ids whose elements are page furniture, not article text.
const SKIPPED_MARKERS: [&str; 26] = [
    "navbox",
    "vertical-navbox",
    "toc",
    "mw-editsection",
    "reference",
    "references",
    "reflist",
    "mw-references-wrap",
    "printfooter",
    "catlinks",
    "noprint",
    "mw-jump-link",
    "mw-cite-backlink",
    "navigation-not-searchable",
    "wds-global-navigation",
    "global-navigation",
    "page-footer",
    "license-description",
    "ad-slot",
    "advertisement",
    "cookie-banner",
    "mw-empty-elt",
    "sistersitebox",
    "metadata",
    "shortdescription",
    "mw-indicators",
];

/// The title and readable Markdown of a whole HTML document. `base` makes relative links absolute.
pub fn readable_document(html: &str, base: Option<&Url>) -> Readable {
    let document = Html::parse_document(html);
    let title = page_title(&document);
    let markdown = match ROOTS.iter().find_map(|selector| first(&document, selector)) {
        Some(root) => render(root, base),
        None => render(document.root_element(), base),
    };
    Readable { title, markdown }
}

/// `markdown` with every link written as its text alone.
pub fn without_links(markdown: &str) -> String {
    static LINK: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let link = LINK
        .get_or_init(|| regex::Regex::new(r"\[([^\]\n]*)\]\(https?://[^)\s]*\)").expect("a valid pattern"));
    link.replace_all(markdown, "$1").into_owned()
}

/// The readable Markdown of an HTML fragment, such as a MediaWiki API's parsed article.
pub fn readable_fragment(html: &str, base: Option<&Url>) -> String {
    let fragment = Html::parse_fragment(html);
    match first(&fragment, ".mw-parser-output") {
        Some(root) => render(root, base),
        None => render(fragment.root_element(), base),
    }
}

fn first<'a>(document: &'a Html, selector: &str) -> Option<ElementRef<'a>> {
    let selector = Selector::parse(selector).ok()?;
    document.select(&selector).next()
}

fn page_title(document: &Html) -> String {
    TITLES
        .iter()
        .filter_map(|selector| first(document, selector))
        .map(|element| collapse(&element.text().collect::<String>()))
        .find(|title| !title.is_empty())
        .unwrap_or_default()
}

/// Runs of whitespace (and no-break spaces) as one space, trimmed.
pub fn collapse(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c == '\u{a0}')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn skipped(element: &ElementRef<'_>) -> bool {
    let value = element.value();
    let name = value.name();
    if SKIPPED_ELEMENTS.contains(&name) {
        return true;
    }
    let infobox = value.classes().any(|class| class.contains("infobox"));
    if name == "aside" && !infobox {
        return true;
    }
    if value.attr("hidden").is_some() || value.attr("aria-hidden") == Some("true") {
        return true;
    }
    if value.attr("style").is_some_and(|style| style.replace(' ', "").contains("display:none")) {
        return true;
    }
    if value.classes().any(|class| SKIPPED_MARKERS.contains(&class)) {
        return true;
    }
    value.id().is_some_and(|id| SKIPPED_MARKERS.contains(&id) || id == "toc")
}

fn render(root: ElementRef<'_>, base: Option<&Url>) -> String {
    let mut writer = Writer { out: String::new(), lists: Vec::new(), base };
    writer.children(root);
    tidy(&writer.out)
}

/// Trailing spaces off every line, at most one blank line in a row, no blank start or end.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    out
}

struct Writer<'u> {
    out: String,
    /// Open lists: ordered, and the next number.
    lists: Vec<(bool, usize)>,
    base: Option<&'u Url>,
}

impl Writer<'_> {
    fn block(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push_str(if self.out.ends_with('\n') { "\n" } else { "\n\n" });
        }
    }

    fn line(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn text(&mut self, text: &str) {
        let leading = text.starts_with(|c: char| c.is_whitespace() || c == '\u{a0}');
        let trailing = text.ends_with(|c: char| c.is_whitespace() || c == '\u{a0}');
        let words = collapse(text);
        if words.is_empty() {
            if (leading || trailing) && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
                self.out.push(' ');
            }
            return;
        }
        if leading && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
            self.out.push(' ');
        }
        self.out.push_str(&words);
        if trailing {
            self.out.push(' ');
        }
    }

    fn children(&mut self, element: ElementRef<'_>) {
        for child in element.children() {
            match child.value() {
                Node::Text(text) => self.text(text),
                Node::Element(_) => {
                    if let Some(child) = ElementRef::wrap(child) {
                        self.element(child);
                    }
                }
                _ => {}
            }
        }
    }

    /// An element's text on one line, with its links.
    fn inline(&self, element: ElementRef<'_>) -> String {
        let mut inner = Writer { out: String::new(), lists: Vec::new(), base: self.base };
        inner.children(element);
        collapse(&inner.out)
    }

    fn link(&self, href: &str) -> Option<String> {
        if href.starts_with('#') || href.starts_with("javascript:") {
            return None;
        }
        let url = match self.base {
            Some(base) => base.join(href).ok()?,
            None => Url::parse(href).ok()?,
        };
        // Parentheses encoded, so a Markdown link's end is unambiguous.
        matches!(url.scheme(), "http" | "https")
            .then(|| url.to_string().replace('(', "%28").replace(')', "%29"))
    }

    fn element(&mut self, element: ElementRef<'_>) {
        if skipped(&element) {
            return;
        }
        let value = element.value();
        if value.classes().any(|class| class == "pi-data") {
            return self.infobox_row(element);
        }
        if value.classes().any(|class| matches!(class, "pi-title" | "pi-header")) {
            self.block();
            let text = self.inline(element);
            if !text.is_empty() {
                self.out.push_str("### ");
                self.out.push_str(&text);
            }
            return self.block();
        }
        match value.name() {
            name @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                let level = usize::from(name.as_bytes()[1] - b'0');
                let text = self.inline(element);
                self.block();
                if !text.is_empty() {
                    self.out.push_str(&"#".repeat(level));
                    self.out.push(' ');
                    self.out.push_str(&text);
                }
                self.block();
            }
            "br" => self.out.push('\n'),
            "hr" => self.block(),
            "ul" | "ol" | "menu" => {
                self.block();
                self.lists.push((value.name() == "ol", 1));
                self.children(element);
                self.lists.pop();
                self.block();
            }
            "li" => {
                self.line();
                let depth = self.lists.len().max(1);
                self.out.push_str(&"  ".repeat(depth - 1));
                match self.lists.last_mut() {
                    Some((true, number)) => {
                        self.out.push_str(&format!("{number}. "));
                        *number += 1;
                    }
                    _ => self.out.push_str("- "),
                }
                self.children(element);
                self.line();
            }
            "dt" => {
                self.line();
                let text = self.inline(element);
                if !text.is_empty() {
                    self.out.push_str(&format!("**{text}**"));
                }
                self.line();
            }
            "dd" => {
                self.line();
                self.out.push_str(": ");
                self.children(element);
                self.line();
            }
            "table" => self.table(element),
            "pre" => {
                self.block();
                let text: String = element.text().collect();
                self.out.push_str("```\n");
                self.out.push_str(text.trim_matches('\n'));
                self.out.push_str("\n```");
                self.block();
            }
            "blockquote" => {
                let mut inner = Writer { out: String::new(), lists: Vec::new(), base: self.base };
                inner.children(element);
                let quoted = tidy(&inner.out);
                self.block();
                for line in quoted.lines() {
                    self.out.push_str("> ");
                    self.out.push_str(line);
                    self.out.push('\n');
                }
                self.block();
            }
            "a" => {
                let text = self.inline(element);
                if text.is_empty() {
                    return;
                }
                match value.attr("href").and_then(|href| self.link(href)) {
                    Some(url) => self.text(&format!("[{text}]({url})")),
                    None => self.text(&text),
                }
            }
            "p" | "div" | "section" | "article" | "main" | "header" | "figure" | "figcaption" | "center"
            | "details" | "summary" | "aside" | "dl" | "address" | "caption" => {
                self.block();
                self.children(element);
                self.block();
            }
            _ => self.children(element),
        }
    }

    fn infobox_row(&mut self, element: ElementRef<'_>) {
        let part = |class: &str| {
            Selector::parse(&format!(".{class}"))
                .ok()
                .and_then(|selector| element.select(&selector).next())
                .map(|part| self.inline(part))
                .unwrap_or_default()
        };
        let (label, value) = (part("pi-data-label"), part("pi-data-value"));
        if value.is_empty() {
            return;
        }
        self.line();
        if label.is_empty() {
            self.out.push_str(&format!("- {value}"));
        } else {
            self.out.push_str(&format!("- **{label}:** {value}"));
        }
        self.line();
    }

    fn table(&mut self, table: ElementRef<'_>) {
        let rows = Selector::parse("tr").expect("a valid selector");
        let cells = Selector::parse("th, td").expect("a valid selector");
        let mut lines: Vec<(bool, Vec<String>)> = Vec::new();
        for row in table.select(&rows) {
            // A row of a nested table belongs to that table.
            let nested = row
                .ancestors()
                .filter_map(ElementRef::wrap)
                .find(|ancestor| ancestor.value().name() == "table");
            if nested.map(|owner| owner.id()) != Some(table.id()) {
                continue;
            }
            let mut header = true;
            let mut texts = Vec::new();
            for cell in row.select(&cells) {
                let owner = cell
                    .ancestors()
                    .filter_map(ElementRef::wrap)
                    .find(|ancestor| ancestor.value().name() == "tr");
                if owner.map(|owner| owner.id()) != Some(row.id()) || skipped(&cell) {
                    continue;
                }
                header &= cell.value().name() == "th";
                let mut text = self.inline(cell).replace('|', "/");
                if text.chars().count() > 300 {
                    text = text.chars().take(300).collect::<String>() + "…";
                }
                texts.push(text);
            }
            if texts.iter().any(|text| !text.is_empty()) {
                lines.push((header, texts));
            }
        }
        if lines.is_empty() {
            return;
        }
        self.block();
        let columns = lines.iter().map(|(_, texts)| texts.len()).max().unwrap_or(0);
        if columns <= 1 {
            for (_, texts) in &lines {
                self.out.push_str(&format!("- {}\n", texts.join(" ")));
            }
            return self.block();
        }
        for (index, (header, texts)) in lines.iter().enumerate() {
            self.out.push_str(&format!("| {} |\n", texts.join(" | ")));
            if index == 0 && *header {
                self.out.push_str(&format!("|{}\n", " --- |".repeat(texts.len())));
            }
        }
        self.block();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wiki_article_reads_as_markdown_without_its_furniture() {
        let html = r#"<!doctype html><html><head><title>Rex Tower - Example Wiki</title>
            <script>var tracker = 1;</script></head><body>
            <nav><a href="/">Home</a> <a href="/wiki/Special:Random">Random</a></nav>
            <h1 id="firstHeading">Rex Tower</h1>
            <div id="mw-content-text"><div class="mw-parser-output">
              <aside class="portable-infobox"><h2 class="pi-title">Rex Tower</h2>
                <div class="pi-item pi-data"><h3 class="pi-data-label">Affiliation</h3>
                  <div class="pi-data-value"><a href="/wiki/Night_Guild">Night Guild</a></div></div>
                <div class="pi-item pi-data"><h3 class="pi-data-label">Home</h3>
                  <div class="pi-data-value">Harrowmere</div></div></aside>
              <div id="toc" class="toc">Contents 1 History</div>
              <p><b>Rex Tower</b> is a thief of the <a href="/wiki/Night_Guild">Night Guild</a>.<sup class="reference">[1]</sup></p>
              <h2>History<span class="mw-editsection">[edit]</span></h2>
              <p>Born in   Harrowmere,&nbsp;she
                 left at twelve.</p>
              <ul><li>First theft</li><li>The <i>Glass Crown</i> job</li></ul>
              <table class="wikitable"><tr><th>Year</th><th>Event</th></tr>
                <tr><td>301</td><td>Joined the guild</td></tr></table>
              <div class="navbox">Guild members: lots of links</div>
              <div style="display: none">hidden text</div>
            </div></div>
            <footer>Content is available under CC BY-SA.</footer></body></html>"#;
        let base = Url::parse("https://example.fandom.com/wiki/Rex_Tower").unwrap();
        let page = readable_document(html, Some(&base));
        assert_eq!(page.title, "Rex Tower");
        assert_eq!(
            page.markdown,
            "### Rex Tower\n\n\
             - **Affiliation:** [Night Guild](https://example.fandom.com/wiki/Night_Guild)\n\
             - **Home:** Harrowmere\n\n\
             Rex Tower is a thief of the [Night Guild](https://example.fandom.com/wiki/Night_Guild).\n\n\
             ## History\n\n\
             Born in Harrowmere, she left at twelve.\n\n\
             - First theft\n\
             - The Glass Crown job\n\n\
             | Year | Event |\n\
             | --- | --- |\n\
             | 301 | Joined the guild |"
        );
    }

    #[test]
    fn a_page_without_an_article_uses_main_then_body() {
        let page = readable_document(
            "<html><body><header>Site</header><main><h1>Title</h1><p>One.</p></main><p>Outside.</p></body></html>",
            None,
        );
        assert_eq!(page.title, "Title");
        assert_eq!(page.markdown, "# Title\n\nOne.");
        let body = readable_document(
            "<p>Just <a href='javascript:x()'>this</a>.</p><ol><li>a</li><li>b</li></ol>",
            None,
        );
        assert_eq!(body.markdown, "Just this.\n\n1. a\n2. b");
    }

    #[test]
    fn an_api_fragment_reads_from_its_parser_output() {
        let text = readable_fragment(
            r#"<div class="mw-parser-output"><p>Fragment <a href="/wiki/X">link</a>.</p><blockquote><p>Quoted.</p></blockquote><pre>code
  kept</pre></div>"#,
            Some(&Url::parse("https://w.example.org/wiki/Page").unwrap()),
        );
        assert_eq!(
            text,
            "Fragment [link](https://w.example.org/wiki/X).\n\n> Quoted.\n\n```\ncode\n  kept\n```"
        );
        assert_eq!(without_links(&text), "Fragment link.\n\n> Quoted.\n\n```\ncode\n  kept\n```");
        let base = Url::parse("https://w.example.org/").unwrap();
        let paren = readable_fragment("<p><a href='/wiki/Sun_(star)'>Sun</a></p>", Some(&base));
        assert_eq!(paren, "[Sun](https://w.example.org/wiki/Sun_%28star%29)");
        assert_eq!(without_links(&paren), "Sun");
    }
}
