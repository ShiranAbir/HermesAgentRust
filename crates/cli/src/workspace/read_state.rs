use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::FileVersion;

const MAX_PATHS: usize = 1_000;
const MAX_RANGES: usize = 128;

#[derive(Default)]
pub(super) struct ReadState(VecDeque<(PathBuf, Coverage)>);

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
            .0
            .iter()
            .position(|(candidate, _)| candidate == path)
            .and_then(|index| self.0.remove(index));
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
        if self.0.len() == MAX_PATHS {
            self.0.pop_front();
        }
        self.0.push_back((path, coverage));
    }

    pub(super) fn baseline(&self, path: &Path) -> Option<&FileVersion> {
        self.0.iter().find_map(|(candidate, coverage)| {
            (path == candidate && coverage.complete).then_some(&coverage.version)
        })
    }
}
