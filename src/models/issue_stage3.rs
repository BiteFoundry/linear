use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueHistoryEntry {
    pub id: String,
    pub created_at: String,
    pub actor: String,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueTemplate {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub template_data: serde_json::Value,
    pub team_id: Option<String>,
    pub sort_order: f64,
}

#[derive(Debug, Default)]
pub struct TemplateDefaults {
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<i32>,
    pub label_ids: Option<Vec<String>>,
}

pub(crate) fn describe_change(
    changes: &mut Vec<String>,
    field: &str,
    from: Option<&str>,
    to: Option<&str>,
) {
    if from != to {
        changes.push(format!(
            "Changed {field}: {} → {}",
            from.unwrap_or("None"),
            to.unwrap_or("None")
        ));
    }
}

impl IssueTemplate {
    pub fn defaults(&self) -> TemplateDefaults {
        // Read each supported field independently of other template settings.
        let data = &self.template_data;
        TemplateDefaults {
            title: data["title"].as_str().map(str::to_owned),
            description: data["description"].as_str().map(str::to_owned),
            priority: data["priority"]
                .as_i64()
                .and_then(|p| i32::try_from(p).ok()),
            label_ids: data["labelIds"].as_array().map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str().map(str::to_owned))
                    .collect()
            }),
        }
    }
}
