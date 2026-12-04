use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::FileVersion;

const MAX_PATHS: usize = 1_000;
const MAX_RANGES: usize = 128;

#[derive(Default)]
pub(super) struct ReadState {
    coverage: VecDeque<(PathBuf, Coverage)>,
    pages: VecDeque<SeenPage>,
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
        if self.coverage.len() == MAX_PATHS {
            self.coverage.pop_front();
        }
        self.coverage.push_back((path, coverage));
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
