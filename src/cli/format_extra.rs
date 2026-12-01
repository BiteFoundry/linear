//! Terminal formatters for inbox, project, document, initiative, and saved-view commands.

use crate::models::{
    CustomView, DocumentSearchHit, InitiativeDetail, IssueDetail, LinearDocument, LinearInitiative,
    LinearNotification, LinearProject, ProjectDetail, ProjectUpdate,
};

fn percent(progress: f64) -> i64 {
    (progress * 100.0).round() as i64
}

/// Prints an issue's relations and attachments. `bullet` starts each row and `heading`
/// formats a section title, so the plain and Markdown layouts share this.
pub fn print_issue_extras(
    detail: &IssueDetail,
    bullet: &str,
    heading: impl Fn(&str, usize) -> String,
) {
    if !detail.relations.is_empty() {
        println!("\n{}", heading("Relations", detail.relations.len()));
        for rel in &detail.relations {
            println!(
                "{bullet}{} {} {} ({})",
                rel.kind.label(),
                rel.other_identifier,
                rel.other_title,
                rel.id
            );
        }
    }
    if !detail.attachments.is_empty() {
        println!("\n{}", heading("Attachments", detail.attachments.len()));
        for att in &detail.attachments {
            println!("{bullet}{} <{}>", att.title, att.url);
        }
    }
}

pub fn print_notifications(notifications: &[LinearNotification]) {
    if notifications.is_empty() {
        println!("Inbox is empty.");
        return;
    }
    for n in notifications {
        let marker = if n.is_unread() { "*" } else { " " };
        let title = n.subject_title().unwrap_or("");
        let subject = match &n.issue_identifier {
            Some(key) => format!("{key} {title}"),
            None => title.to_string(),
        };
        let actor = n.actor_name.as_deref().unwrap_or("Linear");
        println!(
            "{marker} {:<14} {:<22} {subject} ({actor}, {})",
            n.id,
            n.kind_label(),
            n.created_at
        );
        if let Some(until) = &n.snoozed_until_at {
            println!("    snoozed until {until}");
        }
    }
}

pub fn print_project_detail(detail: &ProjectDetail) {
    let p = &detail.project;
    println!(
        "{} — {}",
        p.name,
        p.status_name.as_deref().unwrap_or(&p.state)
    );
    println!(
        "  progress={}% | health={} | lead={} | target={}",
        percent(p.progress),
        p.health.map_or("-", |h| h.label()),
        p.lead_name.as_deref().unwrap_or("-"),
        p.target_date.as_deref().unwrap_or("-"),
    );
    if let Some(url) = &p.url {
        println!("  {url}");
    }
    if let Some(desc) = p.description.as_deref().filter(|d| !d.trim().is_empty()) {
        println!("\n{desc}");
    }
    if let Some(content) = &detail.overview.content {
        println!("\n{content}");
    }
    if !detail.overview.members.is_empty() {
        let members: Vec<_> = detail
            .overview
            .members
            .iter()
            .map(|m| m.display_name.as_str())
            .collect();
        println!("  Members: {}", members.join(", "));
    }
    if !detail.overview.label_names.is_empty() {
        println!("  Labels: {}", detail.overview.label_names.join(", "));
    }
    for link in &detail.overview.external_links {
        println!("  {}: {}", link.label, link.url);
    }
    if !detail.milestones.is_empty() {
        println!("\nMilestones ({}):", detail.milestones.len());
        for m in &detail.milestones {
            println!(
                "  {:>3}%  {}  {} ({})",
                percent(m.progress),
                m.target_date.as_deref().unwrap_or("          "),
                m.name,
                m.id,
            );
        }
    }
    if !detail.updates.is_empty() {
        println!("\nUpdates ({}):", detail.updates.len());
        print_project_updates(&detail.updates);
    }
}

pub fn print_project_updates(updates: &[ProjectUpdate]) {
    if updates.is_empty() {
        println!("No status updates.");
        return;
    }
    for u in updates {
        println!(
            "  [{}] {} — {} ({})",
            u.created_at,
            u.user_name.as_deref().unwrap_or("Unknown"),
            u.health.map_or("no health", |h| h.label()),
            u.id,
        );
        for line in u.body.lines() {
            println!("    {line}");
        }
    }
}

pub fn print_project_line(verb: &str, p: &LinearProject) {
    println!(
        "{verb} project {} [{}] ({})",
        p.name,
        p.status_name.as_deref().unwrap_or(&p.state),
        p.id
    );
}

pub fn print_documents(documents: &[LinearDocument]) {
    if documents.is_empty() {
        println!("No documents found.");
        return;
    }
    for d in documents {
        let home = d
            .project_name
            .as_deref()
            .or(d.initiative_name.as_deref())
            .unwrap_or("-");
        println!(
            "{:<14} {:<24} {}  ({})",
            d.slug_id, home, d.title, d.updated_at
        );
    }
}

/// Prints a document; in `--print` mode as plain Markdown ready to pipe into a file.
pub fn print_document(d: &LinearDocument, markdown: bool) {
    let content = d.content.as_deref().unwrap_or("");
    if markdown {
        println!("# {}\n\n{content}", d.title);
        return;
    }
    println!("{} ({})", d.title, d.slug_id);
    println!(
        "  project={} | updated={} | {}",
        d.project_name.as_deref().unwrap_or("-"),
        d.updated_at,
        d.url
    );
    if !content.trim().is_empty() {
        println!("\n{content}");
    }
}

pub fn print_document_hits(hits: &[DocumentSearchHit]) {
    if hits.is_empty() {
        println!("No matching documents found.");
        return;
    }
    for hit in hits {
        println!(
            "{:<14} {} — {}",
            hit.document.slug_id, hit.document.title, hit.snippet
        );
    }
}

pub fn print_initiatives(initiatives: &[LinearInitiative]) {
    if initiatives.is_empty() {
        println!("No initiatives found.");
        return;
    }
    for i in initiatives {
        println!(
            "{:<14} {:<10} {:<10} {} (projects: {})",
            i.id,
            i.status,
            i.health.map_or("-", |h| h.label()),
            i.name,
            i.project_ids.len()
        );
    }
}

pub fn print_initiative_detail(detail: &InitiativeDetail) {
    let i = &detail.initiative;
    println!("{} — {}", i.name, i.status);
    println!(
        "  health={} | owner={} | target={}",
        i.health.map_or("-", |h| h.label()),
        i.owner_name.as_deref().unwrap_or("-"),
        i.target_date.as_deref().unwrap_or("-"),
    );
    if let Some(desc) = i.description.as_deref().filter(|d| !d.trim().is_empty()) {
        println!("\n{desc}");
    }
    if !detail.projects.is_empty() {
        println!("\nProjects ({}):", detail.projects.len());
        for p in &detail.projects {
            println!("  {:>3}%  {:<10} {}", percent(p.progress), p.state, p.name);
        }
    }
}

pub fn print_views(views: &[CustomView]) {
    if views.is_empty() {
        println!("No saved views found.");
        return;
    }
    for v in views {
        let scope = if v.shared { "shared" } else { "personal" };
        println!("{:<14} {:<8} {:<8} {}", v.id, v.model_name, scope, v.name);
    }
}
