use crate::{
    cache::{safe_path, write_atomic, write_json},
    index,
    model::{Index, Route},
    script::{Analyzer, Compatibility},
    source::Source,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Serialize, Deserialize)]
struct TextReceipt {
    identity: String,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
struct InspectionReceipt {
    identity: String,
    report: Compatibility,
}

#[derive(Clone, Debug, Serialize)]
pub struct AudioCorrection {
    pub variable: String,
    pub resource: String,
}
pub struct Variables {
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
    pub audio_corrections: Vec<AudioCorrection>,
}

#[derive(Clone)]
pub struct Stories {
    pub data: PathBuf,
    pub index: Arc<Index>,
    pub source: Source,
    pub archives: Option<Arc<crate::archives::Archive>>,
    pub progress: Option<Arc<crate::progress::Progress>>,
}
impl Stories {
    pub async fn text(&self, id: &str, summary: bool) -> Result<String> {
        let route = if summary {
            self.index.summaries.get(id)
        } else {
            self.index.stories.get(id)
        };
        if let Some(route) = route {
            return self.read_from(&self.source, route).await;
        }
        if let Some(binding) = self.archive_binding(id, summary).await? {
            let source = self.archive_source(&binding)?;
            return self.read_from(&source, &binding.route).await;
        }
        ensure!(summary, "Unknown story: {id}");
        Ok(String::new())
    }

    fn archive_source(&self, binding: &crate::archives::Binding) -> Result<Source> {
        let source = binding.source(
            &self.data,
            self.source.cancellation(),
            !self.source.manifest.base_url.is_empty(),
        )?;
        Ok(if let Some(progress) = &self.progress {
            source.with_progress(progress.clone())
        } else {
            source
        })
    }

    pub async fn archive_binding(
        &self,
        id: &str,
        summary: bool,
    ) -> Result<Option<crate::archives::Binding>> {
        let Some(archives) = &self.archives else {
            return Ok(None);
        };
        let prefix = if summary {
            "gamedata/story/[uc]info/"
        } else {
            "gamedata/story/"
        };
        let query = crate::archives::Lookup::Asset(format!("{prefix}{id}").to_lowercase());
        if summary {
            return archives.cached(&query);
        }
        let rows = archives
            .find_many(
                &std::collections::BTreeSet::from([query.clone()]),
                &self.source.cancellation(),
                |done, total, label| self.history_progress(done, total, label),
            )
            .await?;
        Ok(rows.get(&query).cloned())
    }
    pub fn history_progress(&self, done: usize, total: usize, label: &str) {
        if let Some(job) = &self.progress {
            job.phase(
                crate::progress::Phase::History,
                "查找历史缺失资源…",
                done,
                total,
                label,
            );
        }
    }

    pub async fn variables(&self, id: &str) -> Result<Variables> {
        let mut variables = if let Some(binding) = self.variable_binding(id).await? {
            let raw = index::read_route(&self.archive_source(&binding)?, &binding.route).await?;
            serde_json::from_value(crate::archives::text::document(&raw)?)
                .context("Historical story variable table is invalid")?
        } else {
            self.index.variables.clone()
        };
        // Published script references with missing aliases. Resolve only the
        // verified audio identities for these stories; official definitions
        // take precedence if the source later supplies them.
        let aliases = match id {
            "activities/act21side/level_act21side_03_beg"
            | "activities/act21side/level_act21side_st03" => vec![(
                "p_atk_smg_n".to_owned(),
                "Sound_Beta_2/Player/p_atk/p_atk_smg_n".to_owned(),
            )],
            "obt/memory/story_broca_1_1" => ["intro", "loop"]
                .into_iter()
                .filter_map(|part| {
                    let path = variables.get(&format!("friend_{part}"))?.as_str()?;
                    path.to_lowercase()
                        .ends_with(&format!("/m_sys_friend_{part}"))
                        .then(|| (format!("sys_friend_{part}"), path.to_owned()))
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut audio_corrections = Vec::new();
        let used = if aliases.is_empty() {
            std::collections::BTreeSet::new()
        } else {
            let script = self.text(id, false).await?;
            let original = variables.clone();
            let cancel = self.source.cancellation();
            crate::runtime::blocking(move || Analyzer::references(&script, &original, &cancel))
                .await??
                .into_iter()
                .filter(|r| matches!(r.command.as_str(), "playsound" | "playmusic"))
                .filter_map(|r| r.raw.strip_prefix('$').map(str::to_owned))
                .collect()
        };
        for (alias, path) in aliases {
            if used.contains(&alias)
                && !variables.contains_key(&alias)
                && self
                    .index
                    .routes
                    .contains_key(&format!("audio/{}", path.to_lowercase()))
            {
                audio_corrections.push(AudioCorrection {
                    variable: alias.clone(),
                    resource: path.clone(),
                });
                variables.insert(alias, serde_json::Value::String(path));
            }
        }
        Ok(Variables {
            values: variables,
            audio_corrections,
        })
    }
    pub async fn variable_binding(&self, id: &str) -> Result<Option<crate::archives::Binding>> {
        if self.index.stories.contains_key(id) {
            return Ok(None);
        }
        let Some(binding) = self.archive_binding(id, false).await? else {
            return Ok(None);
        };
        Ok(Some(
            self.archives
                .as_ref()
                .unwrap()
                .find_at(
                    binding.version_id,
                    &crate::archives::Lookup::Asset("gamedata/story/story_variables".into()),
                    &self.source.cancellation(),
                )
                .await?
                .context("Historical story variable table is missing")?,
        ))
    }

    async fn read_from(&self, source: &Source, route: &Route) -> Result<String> {
        let entry = source
            .manifest
            .entries
            .get(&route.bundle)
            .context("Story bundle missing from source")?;
        let identity = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(
                source.manifest.platform,
                route,
                entry
            ))?)
        );
        let receipt = self
            .data
            .join("text-receipts")
            .join(format!("{identity}.json"));
        let blob_root = self.data.join("text-cache");
        let expected = identity.clone();
        let record = receipt.clone();
        let root = blob_root.clone();
        let cached =
            crate::runtime::blocking(move || read_text_cache(&record, &root, &expected)).await??;
        if let Some(text) = cached {
            return Ok(text);
        }
        let raw = index::read_route(source, route).await?;
        let text = String::from_utf8(raw).context("Official story script is not valid UTF-8")?;
        let bytes = text.as_bytes().to_vec();
        crate::runtime::blocking(move || {
            let sha256 = format!("{:x}", Sha256::digest(&bytes));
            write_atomic(&blob_root.join(&sha256), &bytes)?;
            write_json(&receipt, &TextReceipt { identity, sha256 })
        })
        .await??;
        Ok(text)
    }

    pub async fn inspect(
        &self,
        script: &str,
        variables: &std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Result<Compatibility> {
        let revision = Analyzer::revision();
        let identity = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(script, variables, &revision))?)
        );
        let path = self
            .data
            .join("script-inspection")
            .join(format!("{identity}.json"));
        let script = script.to_owned();
        let variables = variables.clone();
        let cancel = self.source.cancellation();
        crate::runtime::blocking(move || {
            if let Ok(raw) = fs::read(&path) {
                if let Ok(saved) = serde_json::from_slice::<InspectionReceipt>(&raw) {
                    if saved.identity == identity {
                        return Ok(saved.report);
                    }
                }
            }
            let report = Analyzer::compatibility(&script, &variables, &cancel)?;
            write_json(
                &path,
                &InspectionReceipt {
                    identity,
                    report: report.clone(),
                },
            )?;
            Ok(report)
        })
        .await?
    }
}

fn read_text_cache(receipt: &Path, root: &Path, identity: &str) -> Result<Option<String>> {
    let Ok(raw) = fs::read(receipt) else {
        return Ok(None);
    };
    let Ok(record) = serde_json::from_slice::<TextReceipt>(&raw) else {
        return Ok(None);
    };
    if record.identity != identity
        || record.sha256.len() != 64
        || !record.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Ok(None);
    }
    let path = safe_path(root, &record.sha256)?;
    let Ok(raw) = fs::read(path) else {
        return Ok(None);
    };
    if format!("{:x}", Sha256::digest(&raw)) != record.sha256 {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8(raw).context("Cached story script is not valid UTF-8")?,
    ))
}
