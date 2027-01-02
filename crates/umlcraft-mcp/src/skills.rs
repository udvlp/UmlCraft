//! The skills this server ships, as the MCP extension `io.modelcontextprotocol/skills` serves
//! them: a client lists them with `skills/list` (or asks for one with `skills/get`) and reads
//! their files with `resources/read`, under `skill://<name>/<path>`. The files live in
//! `crates/umlcraft-mcp/skills` and are built into the server, so the skills come with each
//! release.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// A skill: a folder with `SKILL.md` first, then the files it refers to.
struct Skill {
    name: &'static str,
    files: &'static [File],
}

struct File {
    path: &'static str,
    text: &'static str,
}

macro_rules! file {
    ($skill:literal, $path:literal) => {
        File { path: $path, text: include_str!(concat!("../skills/", $skill, "/", $path)) }
    };
}

const SKILLS: &[Skill] = &[Skill {
    name: "uml-modeling",
    files: &[
        file!("uml-modeling", "SKILL.md"),
        file!("uml-modeling", "references/sequence-diagrams.md"),
        file!("uml-modeling", "references/structograms.md"),
        file!("uml-modeling", "references/er-diagrams.md"),
        file!("uml-modeling", "references/requirement-diagrams.md"),
        file!("uml-modeling", "references/sysml-block-diagrams.md"),
        file!("uml-modeling", "references/flowcharts.md"),
        file!("uml-modeling", "references/communication-diagrams.md"),
        file!("uml-modeling", "references/data-flow-diagrams.md"),
        file!("uml-modeling", "references/crud-matrices.md"),
        file!("uml-modeling", "references/mind-maps.md"),
        file!("uml-modeling", "references/traceability-maps.md"),
        file!("uml-modeling", "references/timing-diagrams.md"),
    ],
}];

/// What `skills/list` answers: every skill with its files.
pub fn list() -> Value {
    json!({ "skills": SKILLS.iter().map(entry).collect::<Vec<_>>() })
}

/// What `skills/get` answers for the `SKILL.md` at `uri`, if there is one.
pub fn get(uri: &str) -> Option<Value> {
    let skill = SKILLS.iter().find(|s| self::uri(s, &s.files[0]) == uri)?;
    Some(json!({ "skill": entry(skill) }))
}

/// What `resources/read` answers for the skill file at `uri`, if there is one.
pub fn read(uri: &str) -> Option<Value> {
    let file = SKILLS
        .iter()
        .flat_map(|s| s.files.iter().map(move |f| (s, f)))
        .find_map(|(skill, file)| (self::uri(skill, file) == uri).then_some(file))?;
    Some(json!({ "contents": [{ "uri": uri, "mimeType": "text/markdown", "text": file.text }] }))
}

fn uri(skill: &Skill, file: &File) -> String {
    format!("skill://{}/{}", skill.name, file.path)
}

/// A skill as `skills/list` and `skills/get` give it: its `SKILL.md`, the frontmatter of that
/// file and every file with the SHA-256 and the length of its bytes, which the client checks.
fn entry(skill: &Skill) -> Value {
    let resources: Vec<Value> = skill
        .files
        .iter()
        .map(|file| {
            let digest: String =
                Sha256::digest(file.text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
            json!({ "uri": uri(skill, file), "digest": format!("sha256:{digest}"),
                    "size": file.text.len() })
        })
        .collect();
    json!({
        "uri": uri(skill, &skill.files[0]),
        "frontmatter": frontmatter(skill.files[0].text),
        "resources": resources,
    })
}

/// The YAML frontmatter at the top of a `SKILL.md`. Ours holds plain `key: value` lines only,
/// which a test makes sure of, so this reads no more of YAML than that.
fn frontmatter(text: &str) -> Value {
    let mut fields = Map::new();
    let Some(rest) = text.strip_prefix("---\n") else {
        return Value::Object(fields);
    };
    for line in rest.lines().take_while(|l| *l != "---") {
        if let Some((key, value)) = line.split_once(": ") {
            fields.insert(key.trim().to_owned(), Value::String(value.trim().to_owned()));
        }
    }
    Value::Object(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rules of the Agent Skills format a client checks before it loads a skill.
    #[test]
    fn each_skill_is_well_formed() {
        for skill in SKILLS {
            let main = &skill.files[0];
            assert_eq!(main.path, "SKILL.md");
            let fields = frontmatter(main.text);
            assert_eq!(fields["name"], skill.name, "the name is the folder's");
            let name = skill.name;
            assert!(
                (1..=64).contains(&name.len())
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    && !name.starts_with('-')
                    && !name.ends_with('-')
                    && !name.contains("--"),
                "{name}"
            );
            let description = fields["description"].as_str().unwrap();
            assert!((1..=1024).contains(&description.chars().count()));
            // Plain YAML scalars only, as `frontmatter` reads them: one `key: value` per line,
            // no quotes, no other `: ` and no ` #` in a value.
            let head = main.text.strip_prefix("---\n").unwrap();
            let head = &head[..head.find("\n---\n").expect("the frontmatter ends")];
            for line in head.lines() {
                let (_, value) = line.split_once(": ").expect(line);
                assert!(
                    !value.contains(": ")
                        && !value.contains(" #")
                        && !value.starts_with(['"', '\'', '[', '{', '>', '|', '&', '*', '!']),
                    "{line}"
                );
            }
            for file in skill.files {
                assert!(
                    !file.text.contains('\r'),
                    "{}: LF only, as the digest covers it",
                    file.path
                );
            }
        }
    }

    /// Every file `SKILL.md` or a reference links to is one the skill serves.
    #[test]
    fn the_links_between_files_resolve() {
        for skill in SKILLS {
            for file in skill.files {
                let folder = file.path.rsplit_once('/').map_or("", |(dir, _)| dir);
                for (_, rest) in
                    file.text.match_indices("](").map(|(i, _)| file.text.split_at(i + 2))
                {
                    let target = &rest[..rest.find(')').unwrap()];
                    let path = if folder.is_empty() {
                        target.to_owned()
                    } else {
                        format!("{folder}/{target}")
                    };
                    assert!(skill.files.iter().any(|f| f.path == path), "{}: {target}", file.path);
                }
            }
        }
    }

    #[test]
    fn a_skill_is_listed_got_and_read() {
        let listed = list();
        let skill = &listed["skills"][0];
        assert_eq!(skill["uri"], "skill://uml-modeling/SKILL.md");
        assert_eq!(skill["frontmatter"]["name"], "uml-modeling");
        assert_eq!(get("skill://uml-modeling/SKILL.md").unwrap()["skill"], *skill);
        assert!(get("skill://uml-modeling/references/structograms.md").is_none());
        for resource in skill["resources"].as_array().unwrap() {
            let uri = resource["uri"].as_str().unwrap();
            let read = read(uri).unwrap();
            let text = read["contents"][0]["text"].as_str().unwrap();
            assert_eq!(resource["size"], text.len());
            let digest: String =
                Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(resource["digest"], format!("sha256:{digest}"));
        }
        assert!(read("skill://uml-modeling/missing.md").is_none());
    }
}
