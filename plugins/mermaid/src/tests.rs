use tephra_plugin_api::{Align, BlockRequest, Colors, Figure, Output, Plugin as _, Prim, Rgba};

use super::Mermaid;

const LIGHT: Colors = Colors { text: Rgba(34, 34, 34, 1.0), muted: Rgba(92, 92, 92, 1.0), line: Rgba(224, 224, 224, 1.0), background: Rgba(255, 255, 255, 1.0) };
const DARK: Colors = Colors { text: Rgba(218, 218, 218, 1.0), muted: Rgba(153, 153, 153, 1.0), line: Rgba(54, 54, 54, 1.0), background: Rgba(30, 30, 30, 1.0) };

fn render(code: &str, width: f32, colors: Colors) -> Output {
    Mermaid::render_block(&BlockRequest { language: "mermaid".into(), code: code.into(), width, colors, settings: Default::default() })
}

fn draw(code: &str) -> Figure {
    match render(code, 696.0, LIGHT) {
        Output::Figure(f) => f,
        other => panic!("{code}\n{other:?}"),
    }
}

fn texts(f: &Figure) -> Vec<&str> {
    f.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect()
}

fn has(f: &Figure, fill: Rgba) -> bool {
    f.prims.iter().any(|p| matches!(p, Prim::Polygon { fill: c, .. } if *c == fill))
}

#[test]
fn every_kind_of_diagram() {
    for (code, label) in [
        ("flowchart TD\nA[Start] --> B{Is it?}\nsubgraph one [Group]\nB --> C\nend", "Group"),
        ("sequenceDiagram\nAlice->>John: Hello\nloop Daily\nJohn-->>Alice: Hi\nend\nNote right of John: Thinks", "Thinks"),
        ("classDiagram\nAnimal <|-- Duck\nAnimal : +int age", "Duck"),
        ("stateDiagram-v2\n[*] --> Still\nStill --> [*]", "Still"),
        ("erDiagram\nCUSTOMER ||--o{ ORDER : places", "places"),
        ("gantt\ndateFormat YYYY-MM-DD\nsection Work\nA task :a1, 2024-01-01, 30d", "A task"),
        ("pie title Pets\n\"Dogs\" : 386\n\"Cats\" : 85", "Pets"),
        ("mindmap\n  root((Centre))\n    Leaf", "Leaf"),
        ("gitGraph\ncommit\nbranch develop\ncommit", "develop"),
        ("timeline\ntitle History\n2002 : LinkedIn", "LinkedIn"),
        ("journey\ntitle Day\nsection Work\nMake tea: 5: Me", "Make tea"),
        ("quadrantChart\nx-axis Low --> High\nA: [0.3, 0.6]", "A"),
        ("xychart-beta\nx-axis [jan, feb]\nbar [5, 6]", "jan"),
        ("requirementDiagram\nelement thing {\ntype: simulation\n}", "thing"),
        ("C4Context\nPerson(a, \"Customer\")", "Customer"),
        ("sankey-beta\nCoal,Power,30", "Coal"),
        ("block-beta\ncolumns 2\na b", "b"),
        ("packet-beta\n0-15: \"Source\"", "Source"),
        ("kanban\n  Todo\n    [Write]", "Write"),
        ("architecture-beta\nservice db(database)[Store]", "Store"),
        ("radar-beta\naxis m[\"Math\"], s[\"Art\"], e[\"Music\"]\ncurve a[\"Ann\"]{85, 90, 80}", "Math"),
        ("treemap-beta\n\"Section\"\n    \"Leaf\": 12", "Leaf"),
    ] {
        let f = draw(code);
        assert!(texts(&f).iter().any(|t| t.contains(label)), "{label:?} is not in {:?}", texts(&f));
        assert!(f.width <= 696.0 && f.errors.is_empty());
    }
}

/// These are drawn from SVG.
#[test]
fn diagrams_beyond_plain_shapes() {
    let f = draw("sequenceDiagram\nactor A as Alice Smith\nA->>B: Hello there");
    assert!(texts(&f).contains(&"Alice Smith") && texts(&f).contains(&"Hello there"), "{:?}", texts(&f));
    let f = draw("flowchart LR\nA[\"`**Bold** and plain`\"] --o B[\"one<br/>two\"]");
    let centred: Vec<_> = f.prims.iter().filter_map(|p| if let Prim::Text { text, align: Align::Center, .. } = p { Some(text.as_str()) } else { None }).collect();
    assert_eq!(centred, ["Bold and plain", "one", "two"]);
    draw("---\ntitle: Titled\nconfig:\n  look: handDrawn\n  layout: elk\n---\nflowchart LR\nA --> B");
    draw("flowchart LR\nA[\"$$x^2$$\"] --> B[fa:fa-car Car]");
}

#[test]
fn slanted_text_is_drawn_as_outlines() {
    let f = draw("gitGraph\ncommit id: \"abc\"");
    assert!(!texts(&f).contains(&"abc"));
    // at least one ring for each letter, and the holes in a and b
    assert!(f.prims.iter().any(|p| matches!(p, Prim::Area { rings, .. } if rings.len() == 5)));
}

#[test]
fn colours_follow_the_app_unless_the_diagram_has_its_own() {
    let label = |colors| match render("flowchart LR\nA --> B", 696.0, colors) {
        Output::Figure(f) => f.prims.iter().find_map(|p| if let Prim::Text { color, .. } = p { Some(*color) } else { None }).unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!((label(LIGHT), label(DARK)), (LIGHT.text, DARK.text));
    assert!(has(&draw("flowchart LR\nA --> B\nstyle A fill:#ff0000"), Rgba(255, 0, 0, 1.0)));
    let themed = draw("%%{init: {'theme': 'base', 'themeVariables': {'primaryColor': '#ffcccc'}}}%%\nflowchart LR\nA --> B");
    assert!(has(&themed, Rgba(0xff, 0xcc, 0xcc, 1.0)));
}

#[test]
fn wide_diagrams_shrink_to_the_room() {
    let code: String = "flowchart LR\n".to_string() + &(0..12).map(|i| format!("n{i}[Node number {i}] --> n{}\n", i + 1)).collect::<String>();
    let Output::Figure(f) = render(&code, 300.0, LIGHT) else { panic!() };
    assert!((f.width - 300.0).abs() < 0.01 && f.height > 1.0);
    let inside = |(x, y): &(f32, f32)| (-1.0..=f.width + 1.0).contains(x) && (-1.0..=f.height + 1.0).contains(y);
    for p in &f.prims {
        match p {
            Prim::Path { pts, .. } | Prim::Polygon { pts, .. } => assert!(pts.iter().all(inside), "outside: {p:?}"),
            Prim::Text { size, .. } => assert!(*size < 14.0),
            _ => {}
        }
    }
}

#[test]
fn mistakes_are_messages() {
    for code in ["flowchart TD\nA[Start --> B", "", "hello world"] {
        assert!(matches!(render(code, 696.0, LIGHT), Output::Message { error: true, .. }), "{code:?}");
    }
}

#[test]
fn every_library_is_in_the_notices() {
    let notices = include_str!("../THIRD-PARTY.txt");
    let tree = std::process::Command::new(env!("CARGO"))
        .args(["tree", "--locked", "-p", "tephra-mermaid", "--target", "wasm32-unknown-unknown", "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}"])
        .output()
        .unwrap();
    assert!(tree.status.success(), "{}", String::from_utf8_lossy(&tree.stderr));
    let tree = String::from_utf8(tree.stdout).unwrap();
    let missing: Vec<_> = tree
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with("tephra-"))
        .filter(|l| {
            let mut words = l.split_whitespace();
            let (name, version) = (words.next().unwrap(), words.next().unwrap().trim_start_matches('v'));
            !notices.contains(&format!("\n{name} {version}\n"))
        })
        .collect();
    assert!(missing.is_empty(), "run `make notices`: {missing:?}");
}
