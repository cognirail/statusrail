//! `tasks` widget: how much of the session's task list is done.

use super::{Ctx, Spec, placeholder};
use crate::settings::settings;
use crate::style::{self, DANGER, SAFE, WARN};
use crate::transcript::Tasks;

pub const SPEC: Spec = Spec {
    id: "tasks",
    label: "Tasks",
    description: "Completed and total tasks from the session's task list.",
    sample: "Tasks 3/5",
    options: TasksConfig::OPTIONS,
    render,
};

settings! {
    /// The `[tasks]` table of the config file.
    pub struct TasksConfig {
        placeholder: String = "Tasks 0/0".to_owned(), "Placeholder", "Shown while there are no tasks. Empty: hidden until then.";
    }
}

fn render(ctx: &Ctx<'_>) -> Option<String> {
    text(ctx.scan().tasks).or_else(|| placeholder(&ctx.config.tasks.placeholder))
}

fn text(tasks: Tasks) -> Option<String> {
    let Tasks { total, completed } = tasks;
    if total == 0 {
        return None;
    }
    let color = if completed == total {
        SAFE
    } else if completed.saturating_mul(2) >= total {
        WARN
    } else {
        DANGER
    };
    Some(style::paint(color, &format!("Tasks {completed}/{total}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::testing::{self, Sandbox};

    #[test]
    fn color_follows_the_share_done() {
        let painted = |completed, total| text(Tasks { total, completed }).unwrap();
        assert_eq!(painted(5, 5), style::paint(SAFE, "Tasks 5/5"));
        assert_eq!(painted(3, 5), style::paint(WARN, "Tasks 3/5"));
        assert_eq!(painted(1, 5), style::paint(DANGER, "Tasks 1/5"));
        assert_eq!(text(Tasks::default()), None);
    }

    #[test]
    fn reads_the_task_list_from_the_transcript() {
        let sandbox = Sandbox::new("tasks-widget", &[]);
        let transcript = sandbox.dir.join("s1.jsonl");
        let call = |name, input| {
            format!(
                r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"{name}","input":{input}}}]}}}}"#
            )
        };
        let lines = [
            call("TaskCreate", "{}"),
            call("TaskCreate", "{}"),
            call("TaskUpdate", r#"{"taskId":"1","status":"completed"}"#),
        ];
        std::fs::write(&transcript, lines.join("\n") + "\n").unwrap();
        let input = testing::input(&format!(
            r#"{{"session_id":"s1","transcript_path":"{}"}}"#,
            transcript.display()
        ));
        let config = Config::default();
        let ctx = Ctx::new(&input, &config, &sandbox.env);
        let rendered = (SPEC.render)(&ctx).unwrap();
        assert_eq!(style::strip(&rendered), "Tasks 1/2");
    }
}
