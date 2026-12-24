//! Graphs of nodes and edges: ```` ```dot ```` and ```` ```graphviz ```` blocks in Graphviz's DOT
//! language. Layout and look follow what drawings in graph theory need, so they differ from
//! Graphviz's: see `docs/dot-graphs.md`.

mod color;
mod draw;
mod layout;
mod parse;
mod text;

use tephra_plugin_api::{export_plugin, BlockRequest, Output, Plugin};

pub struct DotGraphs;

export_plugin!(DotGraphs);

impl Plugin for DotGraphs {
    fn render_block(request: &BlockRequest) -> Output {
        match parse::parse(&request.code) {
            Ok(graph) => Output::Figure(draw::figure(&graph, request.width, &request.colors)),
            Err(e) => Output::Message { text: format!("DOT graph: {e}"), error: true },
        }
    }
}
