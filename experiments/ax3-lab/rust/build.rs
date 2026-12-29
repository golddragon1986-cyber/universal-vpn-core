//! Pack the UI at build time. Clients that don't advertise gzip (including
//! RouterOS fetch) still receive the original bytes with a known length.
use flate2::{write::GzEncoder, Compression};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

fn pack(dest: &Path, source: &[u8]) -> io::Result<()> {
    let mut writer = GzEncoder::new(Vec::new(), Compression::best());
    writer.write_all(source)?;
    let data = writer.finish()?;
    if fs::read(dest).ok().as_deref() != Some(&data) {
        fs::write(dest, data)?
    }
    Ok(())
}

// Generate a static copy from the actual overview. The public document
// contains only the overview, scoped rule views and the shared rule form.
fn guest(output: &Path) -> io::Result<()> {
    let src = fs::read_to_string("src/native.html")?;
    let block = |start: &str, end: &str| {
        let a = src
            .find(start)
            .unwrap_or_else(|| panic!("missing overview start {start}"));
        let b = src[a..]
            .find(end)
            .unwrap_or_else(|| panic!("missing overview end {end}"));
        &src[a..a + b]
    };
    let head = block("<!doctype html>", "</style>");
    let header = block("<header>", "</header>");
    let overview = block("<section id=\"overview\"", "<section id=\"vpn\"");
    let rules = block("<section id=\"rules\"", "<section id=\"dns\"");
    let editor = block("<dialog id=\"scenario-editor\"", "<details id=\"sr-raw\"");
    let conditions = fs::read_to_string("src/condition_editor.css")?;
    let mut page = format!(
        r#"{head}
{conditions}</style></head>
<body id="guest-home">
{header}</header>
<main aria-label="Главная">
<div id="health" role="status" class="warning" hidden></div>
<div id="loading" class="empty">Получаем данные…</div>
{overview}</main>
<dialog id="guest-rules" aria-labelledby="guest-heading">
  <div class="dialog-card stack">
    <div class="spread guest-heading"><h2 id="guest-heading">Правила</h2>
      <button type="button" class="guest-close" aria-label="Закрыть">×</button></div>
    <p id="guest-rule-status" role="status" hidden></p>
    {rules}
  </div>
</dialog>
{editor}
    </div>
    <textarea id="json-pane" aria-label="JSON правил" spellcheck="false" readonly hidden></textarea>
    <div class="flex wrap rule-footer"><button id="editor-cancel">Закрыть</button></div>
  </div>
</dialog>
<script src="/assets/i18n.js"></script>
<script src="/assets/access.js"></script>
<script src="/assets/guest.js"></script>
</body></html>"#
    );
    for (start, end) in [
        ("<button type=\"button\" id=\"menu-toggle\"", "</button>"),
        ("<section hidden id=\"vpn-health\"", "</section>"),
        ("<section hidden id=\"queue-recent\"", "</section>"),
        ("<div id=\"home-routes\"", "</div>"),
        ("<select id=\"usage-kind\"", "</select>"),
        ("<a hidden id=\"usage-clients\"", "</a>"),
    ] {
        let a = page
            .find(start)
            .unwrap_or_else(|| panic!("missing private control {start}"));
        let b = a + page[a..].find(end).expect("unterminated control") + end.len();
        page.replace_range(a..b, "");
    }
    let mut script = String::new();
    for part in src.split("// <shared-overview>").skip(1) {
        script.push_str(
            part.split_once("// </shared-overview>")
                .expect("missing overview boundary")
                .0,
        );
    }
    // Include the shared condition widgets, not the RouterOS network editor.
    let network = fs::read_to_string("src/network.js")?;
    let (helpers, _) = network
        .split_once("const names={")
        .expect("network form helpers");
    let (_, conditions) = network
        .split_once("const ruleTypes=[")
        .expect("condition types");
    let (conditions, _) = conditions
        .split_once("// Compare half-open intervals")
        .expect("condition widgets");
    script.push_str(helpers);
    script.push_str("const ruleTypes=[");
    script.push_str(conditions);
    script.push_str("\n})();\n");
    for path in [
        "src/rule_form.js",
        "src/scenario_geo.js",
        "src/scenario_rules.js",
        "src/guest.js",
    ] {
        script.push_str("\n");
        script.push_str(&fs::read_to_string(path)?);
    }
    pack(&output.join("guest.html.gz"), page.as_bytes())?;
    pack(&output.join("guest.js.gz"), script.as_bytes())
}
fn main() -> io::Result<()> {
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src");
    for entry in fs::read_dir("src")? {
        let path = entry?.path();
        if !matches!(
            path.extension().and_then(|v| v.to_str()),
            Some("css" | "html" | "js")
        ) {
            continue;
        }
        if path.ends_with("guest.js") {
            continue;
        }
        let dest = output
            .join(path.file_name().unwrap())
            .with_added_extension("gz");
        pack(&dest, &fs::read(path)?)?;
    }
    println!("cargo:rerun-if-changed=../browser-tls/browser_tls.wasm");
    pack(&output.join("browser_tls.wasm.gz"), &fs::read("../browser-tls/browser_tls.wasm")?)?;
    guest(&output)
}
