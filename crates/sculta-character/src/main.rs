use sculta_character::{
    workflow::{self, Request},
    Check, Recipe,
};
use serde_json::json;
use std::{
    env, fs,
    io::{self, Read},
    process::ExitCode,
};

const HELP:&str="sculta-character defaults | catalog | schema [session|batch|check|asset|cutscene|props] | asset|cutscene|props [--root DIR] | --mcp [--root DIR] | session [--root DIR] | batch [--root DIR] | build|check|repair [recipe.json|-] [--role outpost_npc|playable_character] [--max-triangles N] [--max-meshes N] [--out hero.glb] [--viewer hero.html] [--texture paintable|palette] [--atlas color.png] [--preview pose.png] [--draft] [--pose idle|walk|run|wave|attack|hit|death] [--phase 0..1] [--size 128..2048] [--view threequarter|portrait|front|back|left|right|top|iso|quad]";
fn run(args: &[String]) -> Result<bool, String> {
    let (command, rest) = args.split_first().ok_or(HELP)?;
    let result = match command.as_str() {
        "--mcp" | "session" => {
            let roots =
                sculta_core::fs_roots::parse_mcp_root_args(rest, env::var("SCULTA_MCP_ROOT").ok())?;
            if command == "session" {
                return workflow::stream(&roots).map_err(|e| e.to_string());
            }
            workflow::serve(&roots).map_err(|e| e.to_string())?;
            return Ok(true);
        }
        "batch" | "asset" | "cutscene" | "props" => {
            let roots =
                sculta_core::fs_roots::parse_mcp_root_args(rest, env::var("SCULTA_MCP_ROOT").ok())?;
            let args = serde_json::from_reader(io::stdin().lock()).map_err(|e| e.to_string())?;
            match command.as_str() {
                "props" => sculta_character::asset::prop_batch(args, &roots)?,
                "asset" => sculta_character::asset::build(args, &roots)?,
                "cutscene" => sculta_character::asset::cutscene(args, &roots)?,
                _ => workflow::batch(args, &roots)?,
            }
        }
        "schema" if rest == ["props"] => sculta_character::asset::prop_schema(),
        "schema" if rest == ["asset"] => sculta_character::asset::asset_schema(),
        "schema" if rest == ["cutscene"] => sculta_character::asset::sequence_schema(),
        "schema" if rest == ["session"] => workflow::edit_schema(),
        "schema" if rest == ["batch"] => workflow::batch_schema(),
        "schema" if rest == ["check"] => workflow::check_schema(),
        "catalog" if rest.is_empty() => workflow::catalog(),
        "defaults" if rest.is_empty() => json!(Recipe::default()),
        "schema" if rest.is_empty() => workflow::schema(),
        "--help" | "-h" => json!({"usage":HELP}),
        "build" | "check" | "repair" => {
            let mut req = Request::default();
            let mut role = None;
            let mut max_triangles = None;
            let mut max_meshes = None;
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
                if key == "--draft" {
                    req.draft = true;
                    continue;
                }
                let val = args
                    .next()
                    .ok_or_else(|| format!("expected value after {key}"))?;
                match key.as_str() {
                    "--role" => {
                        role = Some(serde_json::from_value(json!(val)).map_err(|e| e.to_string())?)
                    }
                    "--max-triangles" => {
                        max_triangles = Some(val.parse().map_err(|_| "expected a triangle count")?)
                    }
                    "--max-meshes" => {
                        max_meshes = Some(val.parse().map_err(|_| "expected a mesh count")?)
                    }
                    "--out" => req.glb = Some(val.clone()),
                    "--preview" => req.preview = Some(val.clone()),
                    "--atlas" => req.atlas = Some(val.clone()),
                    "--texture" => {
                        req.recipe.texture =
                            serde_json::from_value(json!(val)).map_err(|e| e.to_string())?;
                    }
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
            if command != "build"
                || role.is_some()
                || max_triangles.is_some()
                || max_meshes.is_some()
            {
                req.check = Some(Check {
                    role: role.ok_or("specify --role outpost_npc or --role playable_character")?,
                    max_triangles,
                    max_meshes,
                    repair: command == "repair",
                });
            }
            workflow::execute(req, &[])?.0
        }
        _ => return Err(HELP.into()),
    };
    println!("{result}");
    Ok(result["ok"] != false)
}
fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            println!("{}", json!({"ok":false,"error":error}));
            ExitCode::FAILURE
        }
    }
}
