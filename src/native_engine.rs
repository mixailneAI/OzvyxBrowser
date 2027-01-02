//! Собственный нативный движок OzvyxBrowser.
//!
//! Загрузка и растризация выполняются без WebView и без чужого browser engine.
//! Разбор HTML/CSS, раскладка и отрисовка находятся в этом модуле.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use fontdue::{Font, FontSettings};
use url::Url;

const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
const MAX_PAGE_HEIGHT: u32 = 16_384;
const MAX_HTML_DEPTH: usize = 256;
const PAGE_MARGIN: i32 = 24;

#[derive(Clone, Debug)]
pub struct Node {
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    fn element(tag: &str) -> Self {
        Self {
            tag: tag.to_ascii_lowercase(),
            attrs: BTreeMap::new(),
            children: Vec::new(),
            text: String::new(),
        }
    }

    fn text(text: String) -> Self {
        Self {
            tag: "#text".to_string(),
            attrs: BTreeMap::new(),
            children: Vec::new(),
            text,
        }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }

    fn has_class(&self, class: &str) -> bool {
        self.attr("class")
            .map(|value| value.split_whitespace().any(|item| item == class))
            .unwrap_or(false)
    }
}

#[derive(Clone, Debug)]
pub struct Link {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct RenderedPage {
    pub url: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
    background: u32,
}

impl Canvas {
    pub fn new(width: u32, height: u32, background: u32) -> Self {
        let width = width.max(1);
        let height = height.clamp(1, MAX_PAGE_HEIGHT);
        Self {
            width,
            height,
            pixels: vec![background; width as usize * height as usize],
            background,
        }
    }

    fn ensure_height(&mut self, needed: u32) {
        let needed = needed.min(MAX_PAGE_HEIGHT);
        if needed <= self.height {
            return;
        }
        let new_height = needed
            .max(self.height.saturating_mul(2))
            .min(MAX_PAGE_HEIGHT);
        self.pixels
            .resize(self.width as usize * new_height as usize, self.background);
        self.height = new_height;
    }

    pub fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        if width <= 0 || height <= 0 {
            return;
        }
        self.ensure_height((y.max(0) as u32).saturating_add(height as u32));
        let start_x = x.max(0) as u32;
        let end_x = (x.saturating_add(width)).min(self.width as i32).max(0) as u32;
        let start_y = y.max(0) as u32;
        let end_y = (y.saturating_add(height)).min(self.height as i32).max(0) as u32;
        for row in start_y..end_y {
            let offset = row as usize * self.width as usize;
            for column in start_x..end_x {
                self.pixels[offset + column as usize] = color;
            }
        }
    }

    pub fn text(&mut self, font: Option<&Font>, text: &str, x: f32, y: f32, size: f32, color: u32) {
        let Some(font) = font else {
            return;
        };
        let mut pen_x = x;
        let baseline = y + size;
        for character in text.chars() {
            let (metrics, coverage) = font.rasterize(character, size);
            let left = (pen_x + metrics.xmin as f32) as i32;
            let top = (baseline - metrics.height as f32 - metrics.ymin as f32) as i32;
            for row in 0..metrics.height {
                for column in 0..metrics.width {
                    let alpha = coverage[row * metrics.width + column] as u32;
                    if alpha == 0 {
                        continue;
                    }
                    let px = left + column as i32;
                    let py = top + row as i32;
                    if px < 0 || py < 0 || px >= self.width as i32 {
                        continue;
                    }
                    self.ensure_height(py as u32 + 1);
                    if py >= self.height as i32 {
                        continue;
                    }
                    let offset = py as usize * self.width as usize + px as usize;
                    self.pixels[offset] = blend(self.pixels[offset], color, alpha);
                }
            }
            pen_x += metrics.advance_width;
        }
    }
}

fn blend(destination: u32, source: u32, alpha: u32) -> u32 {
    let alpha = alpha.min(255);
    let inverse = 255 - alpha;
    let channel = |shift: u32| {
        let dst = (destination >> shift) & 0xff;
        let src = (source >> shift) & 0xff;
        ((dst * inverse + src * alpha) / 255) & 0xff
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

pub fn text_width(font: Option<&Font>, text: &str, size: f32) -> f32 {
    let Some(font) = font else {
        return text.chars().count() as f32 * size * 0.55;
    };
    text.chars()
        .map(|character| font.metrics(character, size).advance_width)
        .sum()
}

pub fn load_font() -> Option<Font> {
    let mut candidates = Vec::new();
    if let Some(windows) = std::env::var_os("WINDIR") {
        candidates.push(PathBuf::from(windows).join("Fonts").join("segoeui.ttf"));
    }
    candidates.push(PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"));
    candidates.push(PathBuf::from(r"C:\Windows\Fonts\arial.ttf"));
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path)
            && let Ok(font) = Font::from_bytes(bytes, FontSettings::default())
        {
            return Some(font);
        }
    }
    None
}

pub fn fetch(url: &str) -> Result<(String, String), String> {
    let url = crate::engine::resolve_fetch_url(url)?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .resolver(crate::engine::resolve_socket_addrs)
        .timeout(Duration::from_secs(45))
        .build();
    let response = agent
        .get(&url)
        .set(
            "User-Agent",
            &format!(
                "Mozilla/5.0 (compatible; OzvyxBrowser/{})",
                env!("CARGO_PKG_VERSION")
            ),
        )
        .set("Accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.1")
        .set("Accept-Encoding", "identity")
        .call()
        .map_err(|error| error.to_string())?;
    let final_url = response.get_url().to_string();
    let content_type = response
        .header("Content-Type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if !content_type.is_empty() && !content_type.contains("html") {
        return Err("The response is not an HTML page".to_string());
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_BODY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_BODY_BYTES {
        return Err("The page is too large".to_string());
    }
    let source = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    Ok((final_url, source))
}

pub fn render_html(source: &str, url: &str, width: u32, font: Option<&Font>) -> RenderedPage {
    let document = parse_html(source);
    let rules = collect_css(&document);
    let body = find_element(&document, "body").unwrap_or(&document);
    let parent = Style::default();
    let body_style = style_for(body, &parent, &rules);
    let background = body_style.background.unwrap_or(0x00ff_ffff);
    let mut renderer = Renderer {
        canvas: Canvas::new(width, 1, background),
        font,
        rules,
        base_url: Url::parse(url).unwrap_or_else(|_| Url::parse("https://example.com/").unwrap()),
        links: Vec::new(),
    };
    let mut cursor = Cursor {
        x: PAGE_MARGIN as f32,
        y: PAGE_MARGIN as f32,
    };
    for child in &body.children {
        renderer.render_node(child, &mut cursor, &body_style, None);
    }
    if body.tag == "#text" {
        renderer.render_text(&body.text, &mut cursor, &body_style, None);
    }
    renderer
        .canvas
        .ensure_height((cursor.y as u32).saturating_add(1));
    let height = renderer.canvas.height.max(1);
    renderer
        .canvas
        .pixels
        .truncate(width.max(1) as usize * height as usize);
    RenderedPage {
        url: url.to_string(),
        title: find_title(&document).unwrap_or_else(|| url.to_string()),
        width: width.max(1),
        height,
        pixels: renderer.canvas.pixels,
        links: renderer.links,
    }
}

#[derive(Clone)]
struct Style {
    color: u32,
    background: Option<u32>,
    font_size: f32,
    bold: bool,
    display_none: bool,
    margin_top: f32,
    margin_bottom: f32,
    padding: f32,
    underline: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: 0x0011_1111,
            background: None,
            font_size: 16.0,
            bold: false,
            display_none: false,
            margin_top: 0.0,
            margin_bottom: 0.0,
            padding: 0.0,
            underline: false,
        }
    }
}

#[derive(Clone)]
struct CssRule {
    selector: String,
    declarations: Vec<(String, String)>,
}

struct Renderer<'a> {
    canvas: Canvas,
    font: Option<&'a Font>,
    rules: Vec<CssRule>,
    base_url: Url,
    links: Vec<Link>,
}

struct Cursor {
    x: f32,
    y: f32,
}

impl Renderer<'_> {
    fn render_node(
        &mut self,
        node: &Node,
        cursor: &mut Cursor,
        parent: &Style,
        inherited_link: Option<String>,
    ) {
        if node.tag == "#text" {
            self.render_text(&node.text, cursor, parent, inherited_link);
            return;
        }
        if matches!(
            node.tag.as_str(),
            "head" | "script" | "style" | "meta" | "link"
        ) {
            return;
        }
        let style = style_for(node, parent, &self.rules);
        if style.display_none {
            return;
        }
        match node.tag.as_str() {
            "br" => newline(cursor, style.font_size),
            "hr" => {
                newline(cursor, style.font_size);
                self.canvas.rect(
                    PAGE_MARGIN,
                    cursor.y as i32,
                    self.canvas.width as i32 - PAGE_MARGIN * 2,
                    1,
                    style.color,
                );
                cursor.y += 12.0;
            }
            "img" => {
                let alt = node.attr("alt").unwrap_or("");
                if alt.is_empty() {
                    self.canvas
                        .rect(cursor.x as i32, cursor.y as i32, 48, 32, 0x00dd_dddd);
                    cursor.x += 56.0;
                } else {
                    self.render_text(alt, cursor, &style, inherited_link);
                }
            }
            "input" => {
                let value = node.attr("value").unwrap_or("");
                self.canvas
                    .rect(cursor.x as i32, cursor.y as i32, 180, 28, 0x00ff_ffff);
                self.canvas
                    .rect(cursor.x as i32, cursor.y as i32, 180, 1, 0x0088_8888);
                self.canvas.text(
                    self.font,
                    value,
                    cursor.x + 6.0,
                    cursor.y + 4.0,
                    14.0,
                    style.color,
                );
                cursor.x += 190.0;
            }
            "a" => {
                let link = node
                    .attr("href")
                    .and_then(|href| self.base_url.join(href).ok())
                    .map(|url| url.to_string())
                    .filter(|url| crate::engine::is_external_http(url))
                    .or(inherited_link);
                for child in &node.children {
                    self.render_node(child, cursor, &style, link.clone());
                }
            }
            tag if is_block(tag) => {
                if cursor.x > PAGE_MARGIN as f32 {
                    newline(cursor, parent.font_size);
                }
                cursor.y += style.margin_top;
                cursor.x += style.padding;
                if let Some(background) = style.background {
                    self.canvas.rect(
                        PAGE_MARGIN,
                        cursor.y as i32,
                        self.canvas.width as i32 - PAGE_MARGIN * 2,
                        (style.font_size * 1.4 + style.padding * 2.0) as i32,
                        background,
                    );
                }
                for child in &node.children {
                    self.render_node(child, cursor, &style, inherited_link.clone());
                }
                cursor.x = PAGE_MARGIN as f32 + style.padding;
                cursor.y += style.padding + style.margin_bottom;
                newline(cursor, style.font_size);
                cursor.x = PAGE_MARGIN as f32;
            }
            _ => {
                for child in &node.children {
                    self.render_node(child, cursor, &style, inherited_link.clone());
                }
            }
        }
        if style.underline && node.tag != "a" {}
    }

    fn render_text(
        &mut self,
        text: &str,
        cursor: &mut Cursor,
        style: &Style,
        link: Option<String>,
    ) {
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            return;
        }
        let space_width = text_width(self.font, " ", style.font_size);
        let line_height = style.font_size * 1.35;
        let mut first = true;
        for word in normalized.split(' ') {
            let word_width = text_width(self.font, word, style.font_size);
            if !first
                && cursor.x + space_width + word_width
                    > self.canvas.width as f32 - PAGE_MARGIN as f32
            {
                newline(cursor, style.font_size);
                first = true;
            }
            if !first {
                cursor.x += space_width;
            }
            if cursor.x > PAGE_MARGIN as f32
                && cursor.x + word_width > self.canvas.width as f32 - PAGE_MARGIN as f32
            {
                newline(cursor, style.font_size);
            }
            let start_x = cursor.x;
            self.canvas.text(
                self.font,
                word,
                start_x,
                cursor.y,
                style.font_size,
                style.color,
            );
            if let Some(url) = link
                .as_ref()
                .filter(|url| crate::engine::is_external_http(url))
            {
                self.links.push(Link {
                    x: start_x as i32,
                    y: cursor.y as i32,
                    width: word_width.max(1.0) as i32,
                    height: line_height as i32,
                    url: url.clone(),
                });
                self.canvas.rect(
                    start_x as i32,
                    (cursor.y + line_height - 1.0) as i32,
                    word_width as i32,
                    1,
                    style.color,
                );
            }
            cursor.x += word_width;
            first = false;
        }
    }
}

fn newline(cursor: &mut Cursor, font_size: f32) {
    cursor.x = PAGE_MARGIN as f32;
    cursor.y += font_size * 1.35;
}

fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "html"
            | "body"
            | "div"
            | "p"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "nav"
            | "main"
            | "aside"
            | "ul"
            | "ol"
            | "li"
            | "table"
            | "thead"
            | "tbody"
            | "tr"
            | "form"
            | "blockquote"
            | "pre"
            | "fieldset"
    )
}

fn style_for(node: &Node, parent: &Style, rules: &[CssRule]) -> Style {
    let mut style = Style {
        color: parent.color,
        font_size: parent.font_size,
        bold: parent.bold,
        ..Style::default()
    };
    match node.tag.as_str() {
        "body" => {
            style.background = Some(0x00ff_ffff);
            style.color = 0x0011_1111;
        }
        "h1" => {
            style.font_size = 32.0;
            style.bold = true;
            style.margin_top = 12.0;
            style.margin_bottom = 12.0;
        }
        "h2" => {
            style.font_size = 26.0;
            style.bold = true;
            style.margin_top = 10.0;
            style.margin_bottom = 10.0;
        }
        "h3" | "h4" | "h5" | "h6" => {
            style.font_size = 20.0;
            style.bold = true;
            style.margin_top = 8.0;
            style.margin_bottom = 8.0;
        }
        "p" => style.margin_bottom = 10.0,
        "a" => {
            style.color = 0x0000_00ee;
            style.underline = true;
        }
        "li" => style.margin_bottom = 4.0,
        "pre" => style.font_size = 14.0,
        _ => {}
    }
    for rule in rules {
        if rule
            .selector
            .split(',')
            .any(|selector| selector_matches(node, selector.trim()))
        {
            for (property, value) in &rule.declarations {
                apply_declaration(&mut style, property, value);
            }
        }
    }
    if let Some(inline) = node.attr("style") {
        for (property, value) in parse_declarations(inline) {
            apply_declaration(&mut style, &property, &value);
        }
    }
    style
}

fn apply_declaration(style: &mut Style, property: &str, value: &str) {
    let property = property.trim().to_ascii_lowercase();
    let value = value.trim();
    match property.as_str() {
        "color" => {
            if let Some(color) = parse_color(value) {
                style.color = color;
            }
        }
        "background" | "background-color" => {
            style.background = parse_color(value);
        }
        "font-size" => {
            if let Some(size) = parse_length(value, style.font_size) {
                style.font_size = size.clamp(8.0, 96.0);
            }
        }
        "font-weight" => {
            style.bold = value.eq_ignore_ascii_case("bold")
                || value
                    .parse::<u32>()
                    .map(|weight| weight >= 600)
                    .unwrap_or(false);
        }
        "display" => style.display_none = value.eq_ignore_ascii_case("none"),
        "margin" => {
            if let Some(length) = parse_length(value, 0.0) {
                style.margin_top = length;
                style.margin_bottom = length;
            }
        }
        "margin-top" => {
            if let Some(length) = parse_length(value, 0.0) {
                style.margin_top = length;
            }
        }
        "margin-bottom" => {
            if let Some(length) = parse_length(value, 0.0) {
                style.margin_bottom = length;
            }
        }
        "padding" => {
            if let Some(length) = parse_length(value, 0.0) {
                style.padding = length;
            }
        }
        "text-decoration" | "text-decoration-line" => {
            style.underline = value.to_ascii_lowercase().contains("underline");
        }
        _ => {}
    }
}

fn parse_length(value: &str, relative: f32) -> Option<f32> {
    let value = value.trim();
    if let Some(number) = value.strip_suffix("px") {
        return number.parse::<f32>().ok();
    }
    if let Some(number) = value.strip_suffix("em") {
        return number.parse::<f32>().ok().map(|number| number * relative);
    }
    if let Some(number) = value.strip_suffix("rem") {
        return number.parse::<f32>().ok().map(|number| number * 16.0);
    }
    value.parse::<f32>().ok()
}

fn parse_color(value: &str) -> Option<u32> {
    let value = value.trim().to_ascii_lowercase();
    let named = match value.as_str() {
        "white" => Some(0x00ff_ffff),
        "black" => Some(0x0000_0000),
        "red" => Some(0x00ff_0000),
        "green" => Some(0x0000_8000),
        "blue" => Some(0x0000_00ff),
        "yellow" => Some(0x00ff_ff00),
        "gray" | "grey" => Some(0x0080_8080),
        "transparent" => return Some(0x00ff_ffff),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let Some(hex) = value.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let mut chars = hex.chars();
                let r = chars.next()?.to_digit(16)? * 17;
                let g = chars.next()?.to_digit(16)? * 17;
                let b = chars.next()?.to_digit(16)? * 17;
                Some((r << 16) | (g << 8) | b)
            }
            6 => u32::from_str_radix(hex, 16).ok(),
            _ => None,
        };
    }
    if value.starts_with("rgb(") && value.ends_with(')') {
        let values = value[4..value.len() - 1]
            .split(',')
            .filter_map(|part| part.trim().parse::<u32>().ok())
            .collect::<Vec<_>>();
        if values.len() == 3 {
            return Some(
                ((values[0].min(255)) << 16) | ((values[1].min(255)) << 8) | values[2].min(255),
            );
        }
    }
    None
}

fn selector_matches(node: &Node, selector: &str) -> bool {
    if selector.is_empty() || selector.contains(char::is_whitespace) {
        return false;
    }
    if selector == "*" {
        return true;
    }
    if let Some(class) = selector.strip_prefix('.') {
        return node.has_class(class);
    }
    if let Some(id) = selector.strip_prefix('#') {
        return node.attr("id") == Some(id);
    }
    if let Some((tag, class)) = selector.split_once('.') {
        return node.tag == tag && node.has_class(class);
    }
    if let Some((tag, id)) = selector.split_once('#') {
        return node.tag == tag && node.attr("id") == Some(id);
    }
    node.tag == selector
}

fn parse_declarations(source: &str) -> Vec<(String, String)> {
    source
        .split(';')
        .filter_map(|declaration| {
            let (property, value) = declaration.split_once(':')?;
            Some((property.trim().to_string(), value.trim().to_string()))
        })
        .collect()
}

fn collect_css(document: &Node) -> Vec<CssRule> {
    let mut sources = Vec::new();
    collect_style_sources(document, &mut sources);
    let mut rules = Vec::new();
    for source in sources {
        let source = remove_css_comments(&source);
        for block in source.split('}') {
            let Some((selector, declarations)) = block.split_once('{') else {
                continue;
            };
            let selector = selector.trim();
            if selector.is_empty() || selector.starts_with('@') {
                continue;
            }
            rules.push(CssRule {
                selector: selector.to_string(),
                declarations: parse_declarations(declarations),
            });
        }
    }
    rules
}

fn remove_css_comments(source: &str) -> String {
    let mut result = String::new();
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        result.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("*/") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            return result;
        }
    }
    result.push_str(rest);
    result
}

fn collect_style_sources(node: &Node, output: &mut Vec<String>) {
    if node.tag == "style" {
        output.push(
            node.children
                .iter()
                .map(|child| child.text.clone())
                .collect(),
        );
    }
    for child in &node.children {
        collect_style_sources(child, output);
    }
}

fn find_element<'a>(node: &'a Node, tag: &str) -> Option<&'a Node> {
    if node.tag == tag {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_element(child, tag))
}

fn find_title(node: &Node) -> Option<String> {
    if node.tag == "title" {
        let title = node
            .children
            .iter()
            .map(|child| child.text.clone())
            .collect::<String>()
            .trim()
            .to_string();
        if !title.is_empty() {
            return Some(title);
        }
    }
    node.children.iter().find_map(find_title)
}

fn parse_html(source: &str) -> Node {
    let mut parser = HtmlParser {
        source,
        pos: 0,
        stack: vec![Node::element("#root")],
        suppressed: Vec::new(),
    };
    parser.run()
}

struct HtmlParser<'a> {
    source: &'a str,
    pos: usize,
    stack: Vec<Node>,
    suppressed: Vec<String>,
}

impl HtmlParser<'_> {
    fn run(&mut self) -> Node {
        while self.pos < self.source.len() {
            if self.source[self.pos..].starts_with("<!--") {
                self.pos = self.source[self.pos + 4..]
                    .find("-->")
                    .map(|end| self.pos + 4 + end + 3)
                    .unwrap_or(self.source.len());
                continue;
            }
            if self.source[self.pos..].starts_with("<!") {
                self.pos = self
                    .tag_end(self.pos)
                    .map(|end| end + 1)
                    .unwrap_or(self.source.len());
                continue;
            }
            if !self.suppressed.is_empty() {
                if self.source[self.pos..].starts_with("</") {
                    self.close_suppressed_tag();
                    continue;
                }
                if self.source[self.pos..].starts_with('<')
                    && let Some((node, end, self_closing)) = self.start_tag()
                {
                    if matches!(node.tag.as_str(), "script" | "style") {
                        self.pos = self.raw_text_end(&node.tag, end);
                    } else {
                        if !self_closing && !is_void(&node.tag) {
                            self.suppressed.push(node.tag);
                        }
                        self.pos = end;
                    }
                    continue;
                }
                let next = self.source[self.pos..]
                    .find('<')
                    .map(|offset| self.pos + offset)
                    .unwrap_or(self.source.len());
                self.pos = if next == self.pos { self.pos + 1 } else { next };
                continue;
            }
            if self.source[self.pos..].starts_with("</") {
                self.close_tag();
                continue;
            }
            if self.source[self.pos..].starts_with('<')
                && let Some((node, end, self_closing)) = self.start_tag()
            {
                let raw_text = matches!(node.tag.as_str(), "script" | "style");
                if raw_text {
                    if self.stack.len() >= MAX_HTML_DEPTH {
                        self.pos = self.raw_text_end(&node.tag, end);
                    } else {
                        self.raw_text_node(node, end);
                    }
                } else if self_closing || is_void(&node.tag) {
                    if self.stack.len() < MAX_HTML_DEPTH {
                        self.stack.last_mut().unwrap().children.push(node);
                    }
                    self.pos = end;
                } else if self.stack.len() >= MAX_HTML_DEPTH {
                    self.suppressed.push(node.tag);
                    self.pos = end;
                } else {
                    self.stack.push(node);
                    self.pos = end;
                }
                continue;
            }
            let next = self.source[self.pos..]
                .find('<')
                .map(|offset| self.pos + offset)
                .unwrap_or(self.source.len());
            let next = if next == self.pos { self.pos + 1 } else { next };
            let text = decode_entities(&self.source[self.pos..next]);
            if !text.is_empty() {
                self.stack
                    .last_mut()
                    .unwrap()
                    .children
                    .push(Node::text(text));
            }
            self.pos = next;
        }
        while self.stack.len() > 1 {
            let node = self.stack.pop().unwrap();
            self.stack.last_mut().unwrap().children.push(node);
        }
        self.stack.pop().unwrap()
    }

    fn close_suppressed_tag(&mut self) {
        let Some(end) = self.tag_end(self.pos) else {
            self.pos = self.source.len();
            self.suppressed.clear();
            return;
        };
        let name = self.source[self.pos + 2..end]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(index) = self.suppressed.iter().rposition(|tag| tag == &name) {
            self.suppressed.truncate(index);
        }
        self.pos = end + 1;
    }

    fn raw_text_end(&self, tag: &str, end: usize) -> usize {
        let closing = format!("</{}", tag);
        let close_start = self.source[end..]
            .to_ascii_lowercase()
            .find(&closing)
            .map(|offset| end + offset)
            .unwrap_or(self.source.len());
        if close_start >= self.source.len() {
            return self.source.len();
        }
        self.tag_end(close_start)
            .map(|tag_end| tag_end + 1)
            .unwrap_or(self.source.len())
    }

    fn close_tag(&mut self) {
        let Some(end) = self.tag_end(self.pos) else {
            self.pos = self.source.len();
            return;
        };
        let name = self.source[self.pos + 2..end]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        while self.stack.len() > 1 {
            let node = self.stack.pop().unwrap();
            let matches = node.tag == name;
            self.stack.last_mut().unwrap().children.push(node);
            if matches {
                break;
            }
        }
        self.pos = end + 1;
    }

    fn raw_text_node(&mut self, mut node: Node, end: usize) {
        let closing = format!("</{}", node.tag);
        let close_start = self.source[end..]
            .to_ascii_lowercase()
            .find(&closing)
            .map(|offset| end + offset)
            .unwrap_or(self.source.len());
        node.children
            .push(Node::text(self.source[end..close_start].to_string()));
        self.stack.last_mut().unwrap().children.push(node);
        self.pos = if close_start < self.source.len() {
            self.tag_end(close_start)
                .map(|tag_end| tag_end + 1)
                .unwrap_or(self.source.len())
        } else {
            self.source.len()
        };
    }

    fn start_tag(&self) -> Option<(Node, usize, bool)> {
        let end = self.tag_end(self.pos)?;
        let inner = &self.source[self.pos + 1..end];
        let inner = inner.trim();
        if inner.is_empty() || inner.starts_with('/') || inner.starts_with('!') {
            return None;
        }
        let self_closing = inner.ends_with('/');
        let inner = inner.trim_end_matches('/').trim_end();
        let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
        let tag = inner[..name_end].to_ascii_lowercase();
        if tag.is_empty() || !tag.chars().next()?.is_alphabetic() {
            return None;
        }
        let mut node = Node::element(&tag);
        node.attrs = parse_attributes(&inner[name_end..]);
        Some((node, end + 1, self_closing))
    }

    fn tag_end(&self, start: usize) -> Option<usize> {
        let mut quote = None;
        for (offset, character) in self.source[start..].char_indices() {
            match (quote, character) {
                (Some(active), current) if active == current => quote = None,
                (None, '\'' | '"') => quote = Some(character),
                (None, '>') => return Some(start + offset),
                _ => {}
            }
        }
        None
    }
}

fn parse_attributes(source: &str) -> BTreeMap<String, String> {
    let mut attrs = BTreeMap::new();
    let bytes = source.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        while pos < bytes.len() && (bytes[pos].is_ascii_whitespace() || bytes[pos] == b'/') {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let start = pos;
        while pos < bytes.len()
            && !bytes[pos].is_ascii_whitespace()
            && bytes[pos] != b'='
            && bytes[pos] != b'/'
        {
            pos += 1;
        }
        if start == pos {
            pos += 1;
            continue;
        }
        let name = source[start..pos].to_ascii_lowercase();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let mut value = String::new();
        if pos < bytes.len() && bytes[pos] == b'=' {
            pos += 1;
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if pos < bytes.len() && (bytes[pos] == b'\'' || bytes[pos] == b'"') {
                let quote = bytes[pos];
                pos += 1;
                let value_start = pos;
                while pos < bytes.len() && bytes[pos] != quote {
                    pos += 1;
                }
                value = decode_entities(&source[value_start..pos]);
                pos = (pos + 1).min(bytes.len());
            } else {
                let value_start = pos;
                while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
                    pos += 1;
                }
                value = decode_entities(&source[value_start..pos]);
            }
        }
        attrs.insert(name, value);
    }
    attrs
}

fn is_void(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn decode_entities(source: &str) -> String {
    let mut result = String::new();
    let mut rest = source;
    while let Some(start) = rest.find('&') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find(';') else {
            result.push_str(&rest[start..]);
            return result;
        };
        let entity = &after[..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if entity.starts_with("#x") => u32::from_str_radix(&entity[2..], 16)
                .ok()
                .and_then(char::from_u32),
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(character) = decoded {
            result.push(character);
        } else {
            result.push_str(&rest[start..start + end + 2]);
        }
        rest = &after[end + 1..];
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_original_dom_without_executing_scripts() {
        let document = parse_html(
            "<!doctype html><html><head><style>body{background:#ff0000}</style><script>bad()</script></head><body><h1>Hello</h1><a href=\"/next\">Next</a></body></html>",
        );
        assert!(find_element(&document, "h1").is_some());
        assert!(find_element(&document, "script").is_some());
        let page = render_html(
            "<!doctype html><html><head><style>body{background:#ff0000}</style></head><body><h1>Hello</h1><a href=\"/next\">Next</a></body></html>",
            "https://example.com/guide/",
            320,
            None,
        );
        assert_eq!(page.pixels[0], 0x00ff_0000);
        assert!(
            page.links
                .iter()
                .any(|link| link.url == "https://example.com/next")
        );
        assert!(!page.title.is_empty());
    }

    #[test]
    fn decodes_entities_and_quoted_attributes() {
        let document = parse_html("<p title=\"a > b\">Tom &amp; Jerry&nbsp;</p>");
        let paragraph = find_element(&document, "p").unwrap();
        assert_eq!(paragraph.attr("title"), Some("a > b"));
        assert_eq!(paragraph.children[0].text, "Tom & Jerry ");
    }

    #[test]
    fn literal_less_than_does_not_stall_parser() {
        let document = parse_html("<p>1 < 2</p>");
        let paragraph = find_element(&document, "p").unwrap();
        let text = paragraph
            .children
            .iter()
            .map(|child| child.text.as_str())
            .collect::<String>();
        assert!(text.contains('1'));
        assert!(text.contains('2'));
    }

    #[test]
    fn applies_inline_css_and_wraps_text() {
        let page = render_html(
            "<body style=\"background:#ffffff\"><p style=\"color:#123456\">one two three four five six</p></body>",
            "https://example.com/",
            120,
            None,
        );
        assert!(page.height > 1);
        assert!(page.pixels.len() >= 120);
    }

    #[test]
    fn native_links_cannot_target_the_local_api() {
        let page = render_html(
            "<body><a href=\"http://127.0.0.1:18765/api/settings\">private</a><a href=\"https://example.com/allowed\">public</a></body>",
            "https://example.com/",
            320,
            None,
        );
        assert!(!page.links.iter().any(|link| link.url.contains("18765")));
        assert!(
            page.links
                .iter()
                .any(|link| link.url == "https://example.com/allowed")
        );
    }

    #[test]
    fn deeply_nested_html_is_depth_limited() {
        let mut source = String::from("<body>");
        for _ in 0..1_000 {
            source.push_str("<div>");
        }
        source.push('x');
        for _ in 0..1_000 {
            source.push_str("</div>");
        }
        source.push_str("<p>after</p></body>");
        let document = parse_html(&source);
        assert!(find_element(&document, "p").is_some());
        let page = render_html(&source, "https://example.com/", 120, None);
        assert!(page.height > 0);
    }
}
