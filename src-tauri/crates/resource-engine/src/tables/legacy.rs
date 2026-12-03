use crate::model::{ReviewGroup, ReviewStory, StoryEntry, Trigger};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

fn text(row: &Value, key: &str) -> Option<String> {
    row[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn number(row: &Value, key: &str) -> Result<i32> {
    Ok(i32::try_from(row[key].as_i64().unwrap_or(0))?)
}
fn enumeration(value: &Value, names: &[&str]) -> Result<i32> {
    if value.is_null() {
        return Ok(0);
    }
    if let Some(n) = value.as_i64() {
        ensure!(
            n >= 0 && (n as usize) < names.len(),
            "Unknown historical enum value"
        );
        return Ok(n as i32);
    }
    let value = value.as_str().context("Invalid historical enum")?;
    names
        .iter()
        .position(|s| *s == value)
        .map(|n| n as i32)
        .context(format!("Unknown historical enum: {value}"))
}
pub fn reviews(value: Value) -> Result<Vec<ReviewGroup>> {
    value
        .as_object()
        .context("Invalid historical review table")?
        .iter()
        .map(|(id, row)| {
            ensure!(
                row["id"].as_str() == Some(id),
                "Historical review identity mismatch"
            );
            let stories = row["infoUnlockDatas"]
                .as_array()
                .context("Historical review rows missing")?
                .iter()
                .map(|r| {
                    Ok(ReviewStory {
                        story_id: text(r, "storyId"),
                        story_group: text(r, "storyGroup"),
                        story_dependence: text(r, "storyDependence"),
                        story_code: text(r, "storyCode"),
                        story_name: text(r, "storyName"),
                        story_pic: text(r, "storyPic"),
                        story_info: text(r, "storyInfo"),
                        story_txt: text(r, "storyTxt").map(|s| s.to_lowercase()),
                        avg_tag: text(r, "avgTag"),
                        story_sort: number(r, "storySort")?,
                        story_can_show: number(r, "storyCanShow")?,
                        story_can_enter: number(r, "storyCanEnter")?,
                        unlock_type: enumeration(
                            &r["unLockType"],
                            &["STAGE_CLEAR", "USE_ITEM", "BY_START_TIME", "NOTHING"],
                        )?,
                        required_stages: r["requiredStages"]
                            .as_array()
                            .map(|rows| rows.iter().filter_map(|s| text(s, "stageId")).collect())
                            .unwrap_or_default(),
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(ReviewGroup {
                id: id.clone(),
                name: text(row, "name"),
                entry_type: enumeration(
                    &row["entryType"],
                    &["NONE", "ACTIVITY", "MINI_ACTIVITY", "MAINLINE"],
                )?,
                act_type: enumeration(
                    &row["actType"],
                    &["NONE", "ACTIVITY_STORY", "MINI_STORY", "MAIN_STORY"],
                )?,
                start_time: row["startTime"].as_i64().unwrap_or(0),
                end_time: row["endTime"].as_i64().unwrap_or(0),
                start_show_time: row["startShowTime"].as_i64().unwrap_or(0),
                end_show_time: row["endShowTime"].as_i64().unwrap_or(0),
                story_entry_pic_id: text(row, "storyEntryPicId"),
                story_pic_id: text(row, "storyPicId"),
                story_main_color: text(row, "storyMainColor"),
                custom_type: if row["customType"].is_null() {
                    i32::from(row["useCustom"].as_bool().unwrap_or(false))
                } else {
                    enumeration(
                        &row["customType"],
                        &["NONE", "INFO_ONLY", "LOCK_ONLY", "INFO_AND_LOCK"],
                    )?
                },
                stories,
            })
        })
        .collect()
}

pub fn entries(value: Value) -> Result<Vec<StoryEntry>> {
    value
        .as_object()
        .context("Invalid historical story entry table")?
        .iter()
        .map(|(id, row)| {
            ensure!(
                row["id"].as_str() == Some(id),
                "Historical story entry identity mismatch"
            );
            let trigger = &row["trigger"];
            let kind = enumeration(&trigger["type"], &super::TRIGGERS)?;
            Ok(StoryEntry {
                id: id.to_lowercase(),
                source_id: id.clone(),
                need_commit: row["needCommit"].as_bool().unwrap_or(false),
                repeatable: row["repeatable"].as_bool().unwrap_or(false),
                disabled: row["disabled"].as_bool().unwrap_or(false),
                video_resource: row["videoResource"].as_bool().unwrap_or(false),
                trigger: Trigger {
                    kind,
                    name: super::TRIGGERS[kind as usize].into(),
                    key: text(trigger, "key"),
                    use_regex: trigger["useRegex"].as_bool().unwrap_or(false),
                },
            })
        })
        .collect()
}
