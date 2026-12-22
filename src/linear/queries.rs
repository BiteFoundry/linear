//! Linear GraphQL query definitions.

/// Fetches the authenticated viewer and workspace organization.
pub const QUERY_VIEWER_AND_ORG: &str = r#"
query ViewerAndOrg {
  viewer {
    id
    name
    displayName
    email
    admin
    active
  }
  organization {
    id
    name
    urlKey
  }
}
"#;

// Keep each bootstrap selection identical to its single-connection follow-up query.
macro_rules! workspace_connections {
    ($($spec:ident: $name:literal, $first:literal, $fields:literal;)*) => {
        $(pub(super) const $spec: (&str, usize, &str) = ($name, $first, $fields);)*
        pub const QUERY_WORKSPACE_METADATA: &str = concat!(
            "query WorkspaceMetadata {\n",
            $($name, "(first: ", $first, ") { nodes { ", $fields,
              " } pageInfo { hasNextPage endCursor } }\n",)*
            "projectLabels(first: 250) { nodes { id name color isGroup } pageInfo { hasNextPage endCursor } }
             templates { id name description templateData team { id } sortOrder }
            }"
        );
    }
}

workspace_connections! {
    TEAMS: "teams", 100, "id key name description color cyclesEnabled triageEnabled
        issueEstimationType issueEstimationAllowZero issueEstimationExtended defaultIssueState { id }";
    STATES: "workflowStates", 250, "id name type color position team { id }";
    CYCLES: "cycles", 100, "id number name startsAt endsAt progress isActive scopeHistory
        completedScopeHistory team { id }";
    PROJECTS: "projects", 100, "id name description progress health targetDate startDate url
        archivedAt trashed status { name type } lead { name displayName }";
    LABELS: "issueLabels", 250, "id name color team { id }";
    USERS: "users", 250, "id name displayName email active url";
}

/// Shared GraphQL selection set for a Linear issue node.
pub const ISSUE_FIELDS: &str = r#"
  id
  identifier
  title
  description
  priority
  estimate
  url
  archivedAt
  trashed
  createdAt
  updatedAt
  dueDate
  branchName
  sortOrder
  subIssueSortOrder
  slaStartedAt
  slaMediumRiskAt
  slaHighRiskAt
  slaBreachesAt
  slaType
  completedAt
  canceledAt
  state { id name type }
  team { id key }
  assignee { id name displayName }
  creator { id name displayName }
  projectMilestone { id name }
  snoozedUntilAt
  cycle { id number name }
  project { id name }
  parent { id identifier }
  labels(first: 50) {
    nodes { id name }
  }
"#;

pub(super) const SUBSCRIBER_FIELDS: &str =
    "subscribers(first: 50) { nodes { id name displayName } }";

/// Fetches a Relay-paginated page of issues, optionally filtered by `updatedAt >= $updatedAfter`.
pub fn build_list_issues_query(has_updated_after: bool) -> String {
    if has_updated_after {
        format!(
            r#"
query ListIssuesDelta($first: Int!, $after: String, $updatedAfter: DateTimeOrDuration!) {{
  issues(
    first: $first
    after: $after
    orderBy: updatedAt
    includeArchived: true
    filter: {{ updatedAt: {{ gte: $updatedAfter }} }}
  ) {{
    nodes {{
      {ISSUE_FIELDS}
      {SUBSCRIBER_FIELDS}
    }}
    pageInfo {{
      hasNextPage
      endCursor
    }}
  }}
}}
"#
        )
    } else {
        format!(
            r#"
query ListIssuesPage($first: Int!, $after: String) {{
  issues(
    first: $first
    after: $after
    orderBy: updatedAt
  ) {{
    nodes {{
      {ISSUE_FIELDS}
      {SUBSCRIBER_FIELDS}
    }}
    pageInfo {{
      hasNextPage
      endCursor
    }}
  }}
}}
"#
        )
    }
}

pub(super) const COMMENT_FIELDS: &str = "
  id body createdAt updatedAt editedAt resolvedAt
  resolvingUser { name displayName }
  parent { id }
  user { id name displayName }
  reactions { id emoji user { id name displayName } }
";

/// Fetches a single issue (by UUID or identifier like `ENG-123`) together with its comments,
/// sub-issues, relations, attachments, and reactions.
pub fn build_issue_detail_query() -> String {
    format!(
        r#"
query IssueDetail($id: String!) {{
  issue(id: $id) {{
    {ISSUE_FIELDS}
    {SUBSCRIBER_FIELDS}
    comments(first: 100) {{
      pageInfo {{ hasNextPage endCursor }}
      nodes {{ {COMMENT_FIELDS} }}
    }}
    children(first: 100) {{
      pageInfo {{ hasNextPage endCursor }}
      nodes {{
        {ISSUE_FIELDS}
      }}
    }}
    reactions {{ id emoji user {{ id name displayName }} }}
    relations(first: 50) {{
      pageInfo {{ hasNextPage endCursor }}
      nodes {{ id type relatedIssue {{ id identifier title }} }}
    }}
    inverseRelations(first: 50) {{
      pageInfo {{ hasNextPage endCursor }}
      nodes {{ id type issue {{ id identifier title }} }}
    }}
    attachments(first: 50) {{
      pageInfo {{ hasNextPage endCursor }}
      nodes {{ {attachment_fields} }}
    }}
  }}
}}
"#,
        attachment_fields = super::issue_extras::ATTACHMENT_FIELDS
    )
}
