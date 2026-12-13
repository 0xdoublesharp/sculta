use sculta_character::{
    workflow::{self, Request},
    Recipe,
};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Read},
    process::ExitCode,
};

const HELP:&str="sculta-character defaults | schema | --mcp [--root DIR] | build [recipe.json|-] [--out hero.glb] [--viewer hero.html] [--atlas color.png] [--preview pose.png] [--pose idle|walk|run|wave] [--phase 0..1] [--size 128..2048] [--view threequarter|portrait|front|back|left|right|top|iso|quad]";
fn run() -> Result<Option<Value>, String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (command, rest) = args.split_first().ok_or(HELP)?;
    match command.as_str() {
        "--mcp" => {
            let roots =
                sculta_core::fs_roots::parse_mcp_root_args(rest, env::var("SCULTA_MCP_ROOT").ok())?;
            workflow::serve(&roots).map_err(|e| e.to_string())?;
            Ok(None)
        }
        "defaults" if rest.is_empty() => Ok(Some(json!(Recipe::default()))),
        "schema" if rest.is_empty() => Ok(Some(workflow::schema())),
        "--help" | "-h" => Ok(Some(json!({"usage":HELP}))),
        "build" => {
            let mut req = Request::default();
            let mut args = rest.iter().peekable();
            if args.peek().is_some_and(|s| !s.starts_with("--")) {
                let file = args.next().ok_or(HELP)?;
                let mut text = String::new();
                if file == "-" {
                    io::stdin()
                        .read_to_string(&mut text)
                        .map_err(|e| e.to_string())?;
                } else {
                    text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
                }
                req.recipe = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            }
            while let Some(key) = args.next() {
                let val = args
                    .next()
                    .ok_or_else(|| format!("expected value after {key}"))?;
                match key.as_str() {
                    "--out" => req.glb = Some(val.clone()),
                    "--preview" => req.preview = Some(val.clone()),
                    "--atlas" => req.atlas = Some(val.clone()),
                    "--viewer" => req.viewer = Some(val.clone()),
                    "--view" => req.view = val.clone(),
                    "--pose" => {
                        req.pose =
                            Some(serde_json::from_value(json!(val)).map_err(|e| e.to_string())?)
                    }
                    "--phase" => req.phase = val.parse().map_err(|_| "phase must be a number")?,
                    "--size" => req.size = val.parse().map_err(|_| "size must be an integer")?,
                    _ => return Err(format!("unknown argument {key}")),
                }
            }
            Ok(Some(workflow::execute(req, &[])?.0))
        }
        _ => Err(HELP.into()),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(value) => {
            if let Some(result) = value {
                println!("{result}")
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{}", json!({"ok":false,"error":error}));
            ExitCode::FAILURE
        }
    }
}
