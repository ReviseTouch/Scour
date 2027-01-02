//! Everything else a face may ask of the index: facets, a folder's tree and
//! weight, duplicates, an export.

use super::*;
use scour_core::{
    Entry, Error, FacetRequest, FacetResponse, Page, Result, SearchRequest, SortKey, TreeNode,
};

/// How much CSV goes into one frame of an export. A frame is a line of JSON, so a
/// row per frame pays an envelope and a write each; 128 KB is about two thousand.
const EXPORT_CHUNK: usize = 128 * 1024;
/// How long an export of a `content:` query nobody has searched for yet goes
/// on reading before it writes what it found.
const EXPORT_READING: std::time::Duration = std::time::Duration::from_secs(60);

impl Engine {
    /// The whole matching set, as CSV, in pieces; returns how many rows were written.
    /// `out` returns false to stop, which abandons the walk. Nothing grows with it.
    pub fn export(
        &self,
        query: &str,
        columns: &[String],
        mut out: impl FnMut(String) -> bool,
    ) -> Result<u64> {
        self.shared.reading();
        let sheet = if columns.is_empty() {
            scour_export::Sheet::new(scour_export::Sheet::default_columns())
        } else {
            scour_export::Sheet::new(columns.to_vec())
        };
        let mut buf: Vec<u8> = Vec::with_capacity(EXPORT_CHUNK + 4096);
        sheet.header(&mut buf);

        // A caller that went away is not a query that ran out of rows.
        let mut stopped = false;
        let mut flush = |buf: &mut Vec<u8>, stopped: &mut bool| {
            if buf.is_empty() {
                return true;
            }
            // UTF-8 by construction: rows are built from `String` paths.
            let text = String::from_utf8_lossy(buf).into_owned();
            buf.clear();
            if out(text) {
                true
            } else {
                *stopped = true;
                false
            }
        };

        let mut wrote = 0u64;
        // The index cannot answer `content:`: what was read for it can. The
        // rows of a query already being read, as the screen has them, are
        // written as they are, without disturbing that reading; else it is
        // read now, for as long as an export may wait.
        let ast = self.shared.ast(query);
        if let Some(plan) = crate::content::plan(&ast) {
            let contents = &self.shared.contents;
            if contents.rows(&ast).is_none() {
                let began = std::time::Instant::now();
                loop {
                    let page = Page {
                        offset: 0,
                        limit: 10_000,
                        count_cap: u32::MAX,
                    };
                    let res = contents.page(
                        self.lent(),
                        ast.clone(),
                        plan.clone(),
                        SortKey::default(),
                        true,
                        page,
                    )?;
                    if !res.capped || began.elapsed() > EXPORT_READING {
                        break;
                    }
                }
            }
            for hit in contents.rows(&ast).unwrap_or_default() {
                sheet.row(&hit, &mut buf);
                wrote += 1;
                if buf.len() >= EXPORT_CHUNK && !flush(&mut buf, &mut stopped) {
                    return Ok(wrote);
                }
            }
            flush(&mut buf, &mut stopped);
            return Ok(wrote);
        }
        if let Some(only) = ast.in_zip_mode() {
            if !only {
                self.shared.index.scan(
                    &scour_core::ScanRequest {
                        query: ast.without_in_zip(),
                    },
                    &mut |hit| {
                        sheet.row(hit, &mut buf);
                        wrote += 1;
                        if buf.len() >= EXPORT_CHUNK {
                            return flush(&mut buf, &mut stopped);
                        }
                        true
                    },
                )?;
            }
            if !stopped {
                let roots = self.roots();
                crate::zips::for_each_member_hit(
                    self.shared.index.as_ref(),
                    &roots,
                    &self.shared.zips,
                    &ast,
                    |hit| {
                        sheet.row(hit, &mut buf);
                        wrote += 1;
                        if buf.len() >= EXPORT_CHUNK {
                            return flush(&mut buf, &mut stopped);
                        }
                        true
                    },
                )?;
            }
            if !stopped {
                flush(&mut buf, &mut stopped);
            }
            return Ok(wrote);
        }
        let scanned = self.shared.index.scan(
            &scour_core::ScanRequest {
                query: self.shared.ast(query),
            },
            &mut |hit| {
                sheet.row(hit, &mut buf);
                wrote += 1;
                if buf.len() >= EXPORT_CHUNK {
                    return flush(&mut buf, &mut stopped);
                }
                true
            },
        )?;
        debug_assert_eq!(scanned, wrote);
        if !stopped {
            // The tail, and the header alone when nothing matched.
            flush(&mut buf, &mut stopped);
        }
        Ok(wrote)
    }

    /// Every facet question about one query, answered from one walk.
    pub fn facets(&self, query: &str, by: Vec<scour_core::FacetBy>) -> Result<FacetResponse> {
        self.shared.reading();
        let ast = self.shared.ast(query);
        let reads = crate::content::plan(&ast).is_some();
        let clean = crate::content::without(ast.clone());
        let zip_mode = clean.in_zip_mode();
        // Of the candidates, when the query reads contents: what kinds hold
        // the text is not known until every one of them is read.
        let mut res = if zip_mode == Some(true) {
            FacetResponse::default()
        } else {
            self.shared.index.facets(&FacetRequest {
                query: clean.without_in_zip(),
                by: by.clone(),
            })?
        };
        if let Some(only) = zip_mode {
            let roots = self.roots();
            crate::zips::fold_facets(
                self.shared.index.as_ref(),
                &roots,
                &self.shared.zips,
                &clean,
                only,
                &by,
                &mut res,
            )?;
        }
        // But the total is the list's length in every face, so it is the
        // reading's: the files found, not the files there are to read.
        if reads {
            (res.total, res.capped) = self.shared.contents.found(&ast);
        }
        res.misread = misread(query);
        Ok(res)
    }

    /// One entry, from the index if it is there and from the source if not: a file
    /// created a moment ago is on disk before it is indexed.
    pub fn stat(&self, path: &str) -> Result<Entry> {
        // Only an owning source may answer: `stat` is a bare `symlink_metadata`, so
        // any fallback would disclose every path on the machine.
        let idx = self.owner_of(path).ok_or_else(|| Error::NotFound {
            path: path.to_owned(),
        })?;
        self.shared
            .sources
            .get(idx)
            .ok_or_else(|| Error::NotFound {
                path: path.to_owned(),
            })?
            .stat(path)
    }

    pub fn tree(&self, path: &str, depth: u32, limit: u32) -> Result<TreeNode> {
        self.shared.reading();
        crate::tree::build(
            self.shared.index.as_ref(),
            &self.roots(),
            path,
            depth,
            limit.min(self.shared.opts.result_limit),
        )
    }

    /// What a subtree weighs — all of it, or only the part a query names; an empty
    /// query is the `du` question. Parsed here, so a frontend sends only typed text.
    pub fn usage(&self, path: &str, top: u32, query: &str) -> Result<scour_core::UsageResponse> {
        self.shared.reading();
        // What fills a disk is all of it, whosever it is.
        let asked = match query.trim() {
            "" => scour_core::Ast::default(),
            _ => self.shared.ast(query),
        };
        self.shared.index.usage(&scour_core::UsageRequest {
            path: path.to_owned(),
            top,
            query: asked,
        })
    }

    /// The same file, several times over. The query is built here, not taken, so
    /// nobody can ask for duplicate directories; `result_limit` would clamp it.
    pub fn duplicates(
        &self,
        under: &str,
        opts: &scour_dupes::Options,
    ) -> Result<scour_dupes::Report> {
        self.shared.reading();
        let mut groups = vec![
            scour_core::Group {
                alts: vec![(false, scour_core::Match::IsDir(false))],
            },
            scour_core::Group {
                alts: vec![(
                    false,
                    scour_core::Match::Size(
                        scour_core::Cmp::Ge,
                        opts.min_size.min(i64::MAX as u64) as i64,
                    ),
                )],
            },
        ];
        if !under.is_empty() {
            groups.push(scour_core::Group {
                alts: vec![(false, scour_core::Match::Under(under.to_owned()))],
            });
        }
        let found = self.shared.index.search(&SearchRequest {
            query: scour_core::Ast {
                groups,
                ..Default::default()
            },
            sort: SortKey::Size,
            descending: true,
            page: Page {
                offset: 0,
                limit: CANDIDATES,
                count_cap: CANDIDATES,
            },
        })?;
        let files = found.hits.into_iter().map(|h| {
            let (size, links) = (h.meta.size.max(0) as u64, h.meta.links.max(1) as u64);
            (h.path, size, links)
        });
        // Which files hold the same bytes is for whoever may read them. Without
        // the asker's identity the answer is the index's alone: sizes.
        Ok(self.as_asker(|may_read| {
            let opts = scour_dupes::Options {
                read_budget: if may_read { opts.read_budget } else { 0 },
                ..opts.clone()
            };
            scour_dupes::find_named(files, &opts)
        }))
    }
}
