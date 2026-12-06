use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::FileVersion;

const MAX_PATHS: usize = 1_000;
const MAX_RANGES: usize = 128;

#[derive(Default)]
pub(super) struct ReadState {
    coverage: VecDeque<(PathBuf, Coverage)>,
    pages: VecDeque<SeenPage>,
    /// Upstream `file_state` read stamps: the mtime this task last saw for a
    /// path and whether that view was partial. Refreshed by reads and by
    /// successful writes (a write is an implicit full read).
    seen: VecDeque<(PathBuf, SystemTime, bool)>,
}

struct SeenPage {
    path: PathBuf,
    offset: i64,
    limit: usize,
    version: FileVersion,
    hits: usize,
}

struct Coverage {
    version: FileVersion,
    ranges: Vec<Range<usize>>,
    complete: bool,
}

impl ReadState {
    pub(super) fn record(
        &mut self,
        path: &Path,
        version: FileVersion,
        range: Range<usize>,
        total: usize,
    ) {
        let prior = self
            .coverage
            .iter()
            .position(|(candidate, _)| candidate == path)
            .and_then(|index| self.coverage.remove(index));
        let (path, mut coverage) = match prior {
            Some((path, coverage)) if coverage.version == version => (path, coverage),
            _ => (
                path.to_owned(),
                Coverage {
                    version,
                    ranges: Vec::new(),
                    complete: false,
                },
            ),
        };
        if !coverage.complete {
            if coverage.ranges.len() == MAX_RANGES {
                coverage.ranges.clear();
            }
            coverage.ranges.push(range);
            coverage.ranges.sort_unstable_by_key(|range| range.start);
            let mut merged: Vec<Range<usize>> = Vec::with_capacity(coverage.ranges.len());
            for range in coverage.ranges.drain(..) {
                if let Some(last) = merged.last_mut()
                    && range.start <= last.end
                {
                    last.end = last.end.max(range.end);
                } else {
                    merged.push(range);
                }
            }
            coverage.complete = merged[0] == (0..total);
            if !coverage.complete {
                coverage.ranges = merged;
            }
        }
        let partial = !coverage.complete;
        let modified = coverage.version.stamp.modified.into_std();
        if self.coverage.len() == MAX_PATHS {
            self.coverage.pop_front();
        }
        self.note_seen(&path, modified, partial);
        self.coverage.push_back((path, coverage));
    }

    pub(super) fn note_seen(&mut self, path: &Path, modified: SystemTime, partial: bool) {
        if let Some(index) = self.seen.iter().position(|(seen, ..)| seen == path) {
            self.seen.remove(index);
        } else if self.seen.len() == MAX_PATHS {
            self.seen.pop_front();
        }
        self.seen.push_back((path.to_owned(), modified, partial));
    }

    pub(super) fn seen(&self, path: &Path) -> Option<(SystemTime, bool)> {
        self.seen
            .iter()
            .find_map(|(seen, modified, partial)| (seen == path).then_some((*modified, *partial)))
    }

    pub(super) fn baseline(&self, path: &Path) -> Option<&FileVersion> {
        self.coverage.iter().find_map(|(candidate, coverage)| {
            (path == candidate && coverage.complete).then_some(&coverage.version)
        })
    }

    pub(super) fn repeat(
        &mut self,
        path: &Path,
        offset: i64,
        limit: usize,
        version: &FileVersion,
    ) -> Option<usize> {
        let prior = self.pages.iter_mut().find(|page| {
            page.path == path
                && page.offset == offset
                && page.limit == limit
                && &page.version == version
        })?;
        prior.hits = prior.hits.saturating_add(1);
        Some(prior.hits)
    }

    pub(super) fn remember_page(
        &mut self,
        path: &Path,
        offset: i64,
        limit: usize,
        version: FileVersion,
    ) {
        if let Some(index) = self
            .pages
            .iter()
            .position(|page| page.path == path && page.offset == offset && page.limit == limit)
        {
            self.pages.remove(index);
        } else if self.pages.len() == MAX_PATHS {
            self.pages.pop_front();
        }
        self.pages.push_back(SeenPage {
            path: path.to_owned(),
            offset,
            limit,
            version,
            hits: 0,
        });
    }

    pub(super) fn reset_repeat_hits(&mut self) {
        for page in &mut self.pages {
            page.hits = 0;
        }
    }
}
