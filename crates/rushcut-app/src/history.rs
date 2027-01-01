use rushcut_core::{CanvasStyle, Project, Timeline};

const MAX_STEPS: usize = 200;

/// The undoable part of a project. Media stays in the project when an edit is undone.
#[derive(Debug, Clone, PartialEq)]
struct EditState {
    timeline: Timeline,
    canvas: CanvasStyle,
}

impl EditState {
    fn of(project: &Project) -> Self {
        Self {
            timeline: project.timeline.clone(),
            canvas: project.canvas.clone(),
        }
    }

    fn matches(&self, project: &Project) -> bool {
        self.timeline == project.timeline && self.canvas == project.canvas
    }
}

/// Snapshot-based undo. `commit` is called whenever the user is not mid-gesture, so a whole
/// drag or slider movement becomes a single step.
pub struct History {
    undo: Vec<EditState>,
    redo: Vec<EditState>,
    current: EditState,
}

impl History {
    pub fn new(project: &Project) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            current: EditState::of(project),
        }
    }

    pub fn commit(&mut self, project: &Project) {
        if self.current.matches(project) {
            return;
        }
        let previous = std::mem::replace(&mut self.current, EditState::of(project));
        self.undo.push(previous);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, project: &mut Project) -> bool {
        self.commit(project);
        let Some(state) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.current, state));
        self.restore(project);
        true
    }

    pub fn redo(&mut self, project: &mut Project) -> bool {
        self.commit(project);
        let Some(state) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.current, state));
        self.restore(project);
        true
    }

    fn restore(&self, project: &mut Project) {
        project.timeline = self.current.timeline.clone();
        project.canvas = self.current.canvas.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rushcut_core::ZoomSegment;

    #[test]
    fn undo_redo_and_branching() {
        let mut p = Project::new("t");
        let mut h = History::new(&p);
        let zoom = |t| ZoomSegment::new(t, 2.0, 1.5, 0.5, 0.5);

        p.timeline.zoom_segments.push(zoom(0.0));
        h.commit(&p);
        h.commit(&p); // no change, no step
        p.canvas.padding_px = 99;
        // Undo also captures an edit that was not committed yet.
        assert!(h.undo(&mut p));
        assert_ne!(p.canvas.padding_px, 99);
        assert_eq!(p.timeline.zoom_segments.len(), 1);
        assert!(h.undo(&mut p));
        assert!(p.timeline.zoom_segments.is_empty());
        assert!(!h.undo(&mut p));

        assert!(h.redo(&mut p));
        assert!(h.redo(&mut p));
        assert_eq!(p.canvas.padding_px, 99);

        assert!(h.undo(&mut p));
        p.timeline.zoom_segments.push(zoom(5.0));
        h.commit(&p);
        assert!(!h.can_redo());
    }
}
