//! Opt-in `.zip` member search, facet enrichment, export, and grep integration.
//! Never runs unless the query positively contains `zip:` or `inzip:`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use scour_core::path::split_archive_member;
use scour_core::{
    Ast, EntryId, Facet, FacetBy, FacetGroup, FacetResponse, Group, Hit, Index, Match, Page,
    Result, SearchRequest, SearchResponse, SortKey,
};
use scour_grep::{Budget, Enter, Expr, Ground, Options, Texts};
use scour_zipcache::{Candidate, MemberEval, ZipCache, ZipFile, compare_hits, scan_candidates};

const MAX_ZIPS_SCANNED: u32 = 16_384;
const MAX_MERGED_DISK: u32 = 65_536;

/// Ask the main index for real `.zip` files in scope of `ast`, returning `(files, capped)`.
pub(crate) fn find_zip_files(index: &dyn Index, ast: &Ast) -> Result<(Vec<ZipFile>, bool)> {
    let mut groups = vec![
        Group {
            alts: vec![(false, Match::IsDir(false))],
        },
        Group {
            alts: vec![(false, Match::Ext(vec!["zip".into()]))],
        },
    ];
    for g in &ast.groups {
        if g.alts.len() == 1
            && let (false, Match::Under(d) | Match::ParentIs(d)) = &g.alts[0]
        {
            if let Some((archive, _)) = split_archive_member(&format!("{d}!/x")) {
                if let Some((parent, leaf)) = archive.rsplit_once('/') {
                    let p = if parent.is_empty() { "/" } else { parent };
                    groups.push(Group {
                        alts: vec![(false, Match::ParentIs(p.into()))],
                    });
                    groups.push(Group {
                        alts: vec![(
                            false,
                            Match::NameContains(scour_core::DefaultFolder::of(leaf)),
                        )],
                    });
                }
            } else {
                groups.push(Group {
                    alts: vec![(false, Match::Under(d.clone()))],
                });
            }
        }
    }
    let res = index.search(&SearchRequest {
        query: Ast {
            groups,
            ..Ast::default()
        },
        sort: SortKey::Modified,
        descending: true,
        page: Page {
            offset: 0,
            limit: MAX_ZIPS_SCANNED,
            count_cap: MAX_ZIPS_SCANNED,
        },
    })?;
    let capped = res.capped;
    Ok((
        res.hits
            .into_iter()
            .map(|h| ZipFile {
                source: h.id.source,
                path: h.path,
                size: h.meta.size.max(0) as u64,
                mtime: h.meta.mtime,
            })
            .collect(),
        capped,
    ))
}

/// Stream matching `.zip` member hits for `Engine::export` without materializing all rows.
pub(crate) fn for_each_member_hit(
    index: &dyn Index,
    roots: &[String],
    zips: &ZipCache,
    ast: &Ast,
    mut f: impl FnMut(&Hit) -> bool,
) -> Result<()> {
    let eval = MemberEval::compile(ast)?;
    let ground = Ground::probe(roots.iter().map(|r| scour_core::path::to_path(r)));
    let (zip_files, _) = find_zip_files(index, ast)?;
    let loaded = zips.load_many(&zip_files, &ground);
    for (zf, cz) in &loaded {
        for m in &cz.members {
            if let Some(hit) = eval.test(zf, cz, m)
                && !f(&hit)
            {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Evaluate metadata-only `zip:` / `inzip:` search and merge with disk rows when appropriate.
#[allow(clippy::too_many_arguments)]
pub(crate) fn search_metadata(
    index: &dyn Index,
    roots: &[String],
    zips: &ZipCache,
    ast: &Ast,
    only: bool,
    sort: SortKey,
    descending: bool,
    page: Page,
) -> Result<SearchResponse> {
    let eval = MemberEval::compile(ast)?;
    let ground = Ground::probe(roots.iter().map(|r| scour_core::path::to_path(r)));
    let (zip_files, zips_capped) = find_zip_files(index, ast)?;
    let loaded = zips.load_many(&zip_files, &ground);

    let mut rows_visited = 0u64;
    let mut zip_hits = Vec::new();
    for (zf, cz) in &loaded {
        rows_visited += cz.members.len() as u64;
        for m in &cz.members {
            if let Some(hit) = eval.test(zf, cz, m) {
                zip_hits.push(hit);
            }
        }
    }

    let disk_ast = ast.without_in_zip();
    let include_disk = !only;
    let need = (page.offset as usize).saturating_add(page.limit as usize);

    let (mut all, total, capped) = if include_disk {
        let disk_limit = if page.limit == 0 {
            0
        } else {
            (need as u32).clamp(1, MAX_MERGED_DISK)
        };
        let disk_res = index.search(&SearchRequest {
            query: disk_ast,
            sort,
            descending,
            page: Page {
                offset: 0,
                limit: disk_limit,
                count_cap: page.count_cap,
            },
        })?;
        rows_visited += disk_res.rows_visited;
        let total = disk_res.total.saturating_add(zip_hits.len() as u64);
        let capped =
            zips_capped || disk_res.capped || (page.limit > 0 && need as u32 > MAX_MERGED_DISK);
        let mut combined = disk_res.hits;
        combined.extend(zip_hits);
        (combined, total, capped)
    } else {
        let total = zip_hits.len() as u64;
        (zip_hits, total, zips_capped)
    };

    if page.limit == 0 {
        return Ok(SearchResponse {
            total,
            capped,
            rows_visited,
            ..SearchResponse::default()
        });
    }

    all.sort_unstable_by(|a, b| compare_hits(a, b, sort, descending));
    let from = (page.offset as usize).min(all.len());
    let to = need.min(all.len());
    all.truncate(to);
    if from > 0 {
        all.drain(..from);
    }
    let rows_built = all.len() as u64;
    Ok(SearchResponse {
        hits: all,
        total,
        capped,
        rows_visited,
        rows_built,
        ..SearchResponse::default()
    })
}

/// Pre-filtered and sorted `.zip` file members for `zip:` + `content:` or `grep`.
pub(crate) fn zip_candidates(
    index: &dyn Index,
    ground: &Ground,
    zips: &ZipCache,
    rest_ast: &Ast,
    sort: SortKey,
    descending: bool,
) -> Result<Vec<Candidate>> {
    let eval = MemberEval::compile(rest_ast)?;
    let (zip_files, _) = find_zip_files(index, rest_ast)?;
    let loaded = zips.load_many(&zip_files, ground);

    let mut out = Vec::new();
    for (zf, cz) in &loaded {
        for m in &cz.members {
            if m.is_dir {
                continue;
            }
            if let Some(hit) = eval.test(zf, cz, m) {
                out.push(Candidate {
                    zip_path: zf.path.clone(),
                    hit,
                    inner: cz.inner_path(m).to_owned(),
                    encrypted: m.encrypted,
                    method: m.method,
                    comp_size: m.comp_size,
                    uncomp_size: m.uncomp_size,
                    local_offset: m.local_offset,
                });
            }
        }
    }
    out.sort_unstable_by(|a, b| compare_hits(&a.hit, &b.hit, sort, descending));
    Ok(out)
}

/// Fold matching `.zip` member counts into `FacetResponse` so rails agree with the list.
pub(crate) fn fold_facets(
    index: &dyn Index,
    roots: &[String],
    zips: &ZipCache,
    ast: &Ast,
    only: bool,
    by: &[FacetBy],
    base: &mut FacetResponse,
) -> Result<()> {
    let eval = MemberEval::compile(ast)?;
    let ground = Ground::probe(roots.iter().map(|r| scour_core::path::to_path(r)));
    let (zip_files, zips_capped) = find_zip_files(index, ast)?;
    let loaded = zips.load_many(&zip_files, &ground);

    let mut hits = Vec::new();
    for (zf, cz) in &loaded {
        for m in &cz.members {
            if let Some(hit) = eval.test(zf, cz, m) {
                hits.push(hit);
            }
        }
    }
    if only {
        base.total = 0;
        base.capped = false;
        base.groups = empty_groups(by);
    }
    base.capped |= zips_capped;
    let now = scour_query::now_secs();
    base.total = base.total.saturating_add(hits.len() as u64);
    for group in &mut base.groups {
        add_hits_to_group(group, &hits, now);
    }
    if let Some(first) = base.groups.first() {
        base.by = first.by.clone();
        base.facets = first.facets.clone();
    }
    Ok(())
}

fn empty_groups(by: &[FacetBy]) -> Vec<FacetGroup> {
    by.iter()
        .map(|b| {
            let facets = match b {
                FacetBy::Age { edges } => edges
                    .iter()
                    .map(|e| Facet {
                        key: e.to_string(),
                        count: 0,
                    })
                    .chain(std::iter::once(Facet {
                        key: "older".into(),
                        count: 0,
                    }))
                    .collect(),
                FacetBy::Size { edges } => edges
                    .iter()
                    .map(|e| Facet {
                        key: e.to_string(),
                        count: 0,
                    })
                    .chain(std::iter::once(Facet {
                        key: "larger".into(),
                        count: 0,
                    }))
                    .collect(),
                _ => Vec::new(),
            };
            FacetGroup {
                by: b.clone(),
                facets,
            }
        })
        .collect()
}

fn add_hits_to_group(group: &mut FacetGroup, hits: &[Hit], now: i64) {
    match &group.by {
        FacetBy::Kind => {
            let mut map: HashMap<String, u64> = group
                .facets
                .drain(..)
                .map(|f| (f.key, f.count))
                .collect();
            for h in hits {
                *map.entry(h.kind.token().to_owned()).or_insert(0) += 1;
            }
            group.facets = map
                .into_iter()
                .map(|(key, count)| Facet { key, count })
                .collect();
            group
                .facets
                .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
        }
        FacetBy::Ext { top } => {
            let top = *top as usize;
            let mut map: HashMap<String, u64> = group
                .facets
                .drain(..)
                .map(|f| (f.key, f.count))
                .collect();
            for h in hits.iter().filter(|h| !h.is_dir) {
                let ext = scour_core::ext_of(h.name());
                if !ext.is_empty() {
                    *map.entry(ext).or_insert(0) += 1;
                }
            }
            group.facets = map
                .into_iter()
                .map(|(key, count)| Facet { key, count })
                .collect();
            group
                .facets
                .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
            group.facets.truncate(top);
        }
        FacetBy::Age { edges } => {
            for h in hits {
                let age_days = (now.saturating_sub(h.meta.mtime)).max(0) / 86_400;
                let key = edges
                    .iter()
                    .find(|&&e| age_days <= i64::from(e))
                    .map_or_else(|| "older".into(), |e| e.to_string());
                match group.facets.iter_mut().find(|f| f.key == key) {
                    Some(f) => f.count += 1,
                    None => group.facets.push(Facet { key, count: 1 }),
                }
            }
        }
        FacetBy::Size { edges } => {
            for h in hits {
                let sz = h.meta.size.max(0) as u64;
                let key = edges
                    .iter()
                    .find(|&&e| sz <= e)
                    .map_or_else(|| "larger".into(), |e| e.to_string());
                match group.facets.iter_mut().find(|f| f.key == key) {
                    Some(f) => f.count += 1,
                    None => group.facets.push(Facet { key, count: 1 }),
                }
            }
        }
        FacetBy::Dir { .. } => {}
    }
}

/// Run `Request::Grep` across `.zip` member candidates when `zip:` / `inzip:` is active.
#[allow(clippy::too_many_arguments)]
pub(crate) fn grep_members(
    index: &dyn Index,
    roots: &[String],
    zips: &ZipCache,
    query: &Ast,
    only: bool,
    ask: &crate::GrepAsk,
    enter: Option<Enter>,
    texts: Option< std::sync::Arc<dyn Texts> >,
    mut base: crate::Grepped,
) -> Result<crate::Grepped> {
    let started = Instant::now();
    let ground = Ground::probe(roots.iter().map(|r| scour_core::path::to_path(r)));
    let candidates = zip_candidates(index, &ground, zips, query, ask.sort, ask.descending)?;
    if only {
        base = crate::Grepped::default();
    }
    base.candidates = base.candidates.saturating_add(candidates.len() as u64);
    let want = ask.top as usize;
    let start = (ask.offset as usize).min(candidates.len());
    if start >= candidates.len() || (want > 0 && base.files.len() >= want) {
        if start < candidates.len() {
            base.next = Some(base.next.unwrap_or(ask.offset));
        }
        base.took_us += started.elapsed().as_micros() as u64;
        return Ok(base);
    }
    let expr = Expr::forgiving(
        &ask.needle,
        scour_grep::Letters {
            exact_case: ask.exact_case,
            exact_accents: query.exact_accents,
        },
        scour_core::mistakes_allowed,
    )
    .map_err(|e| scour_core::Error::QuerySyntax {
        at: 0,
        expected: e.to_string(),
    })?;
    let mut options = Options {
        binary: ask.binary,
        markup: ask.markup,
        hits_per_file: ask.hits.max(1) as usize,
        max_size: ask.max_size,
        quiet: ask.background,
        ..Options::default()
    };
    let prior_elapsed = Duration::from_micros(base.took_us);
    let until = if ask.timeout.is_zero() {
        None
    } else {
        Some(Instant::now() + ask.timeout.saturating_sub(prior_elapsed))
    };
    let rem_budget = if ask.read_budget == 0 {
        0
    } else {
        ask.read_budget.saturating_sub(base.read).max(1)
    };
    let mut budget = if ask.read_budget > 0 && base.read >= ask.read_budget {
        let b = Budget::new(1, until);
        b.stop();
        b
    } else {
        Budget::new(rem_budget, until)
    };
    if ask.rate > 0 {
        budget = budget.paced(ask.rate);
    }
    let mut at = start;
    while at < candidates.len() {
        if (want > 0 && base.files.len() >= want) || budget.exhausted() {
            break;
        }
        let step_end = (at + 512).min(candidates.len());
        options.quiet = ask.background || base.scanned > 0;
        let (settled, found) = scan_candidates(
            &expr,
            &options,
            &ground,
            enter.clone(),
            texts.clone(),
            &budget,
            &candidates[at..step_end],
        );
        if settled == 0 {
            break;
        }
        let mut consumed = settled;
        for (rel_idx, hits) in found {
            if want > 0 && base.files.len() >= want {
                consumed = rel_idx;
                break;
            }
            let c = &candidates[at + rel_idx];
            base.files.push(crate::GreppedFile {
                path: c.hit.path.clone(),
                meta: c.hit.meta,
                kind: c.hit.kind,
                hits,
                more: false,
            });
        }
        at += consumed;
        base.scanned = base.scanned.saturating_add(consumed as u64);
        if consumed < step_end - (at - consumed) {
            break;
        }
    }
    base.read = base.read.saturating_add(budget.spent());
    if !only && base.files.len() > 1 {
        let to_hit = |f: &crate::GreppedFile| Hit {
            id: EntryId::inode(scour_core::SourceId(0), 0, 0),
            path: f.path.clone(),
            is_dir: false,
            kind: f.kind,
            meta: f.meta,
            under: None,
            found: Vec::new(),
            twins: 0,
        };
        base.files
            .sort_by(|a, b| compare_hits(&to_hit(a), &to_hit(b), ask.sort, ask.descending));
        if want > 0 && base.files.len() > want {
            base.files.truncate(want);
        }
    }
    if at < candidates.len() {
        let zip_next = u32::try_from(at).unwrap_or(u32::MAX);
        base.next = Some(base.next.map_or(zip_next, |n| n.max(zip_next)));
    }
    let _ = EntryId::path_hash;
    base.took_us += started.elapsed().as_micros() as u64;
    Ok(base)
}
