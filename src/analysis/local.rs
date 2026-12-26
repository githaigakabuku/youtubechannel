//! Offline, transcript-based discovery. This is a deterministic editorial
//! heuristic, not visual scene detection or a prediction of viewer engagement.

use crate::AppState;
use rusqlite::params;
use uuid::Uuid;

const PROVIDER: &str = "local:transcript-v1";
const MIN_DURATION_MS: i64 = 20_000;
const MAX_DURATION_MS: i64 = 90_000;
const TARGET_DURATION_MS: i64 = 45_000;
const MAX_GAP_MS: i64 = 8_000;
const MIN_WORDS: usize = 8;
const MIN_TRANSCRIPT_COVERAGE: f64 = 0.45;
const MAX_CANDIDATES: usize = 10;
const MAX_CUES_PER_WINDOW: usize = 512;

#[derive(Debug, Clone)]
struct Cue {
    start_ms: i64,
    end_ms: i64,
    text: String,
}

#[derive(Debug, PartialEq)]
struct RankedCandidate {
    start_ms: i64,
    end_ms: i64,
    score: f64,
    why_watch: String,
    hook: String,
}

pub(super) fn discover_candidates(
    state: &AppState,
    job_id: &str,
    source_id: &str,
) -> Result<(), String> {
    let (source_duration_ms, cues) = {
        let db = state.db().map_err(|error| error.to_string())?;
        // Tie discovery to the job's actual registered source.
        let source_duration_ms = db
            .query_row(
                "SELECT s.duration_ms FROM sources s JOIN analysis_jobs j ON j.source_id=s.id WHERE s.id=?1 AND j.id=?2",
                params![source_id, job_id],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|error| error.to_string())?;
        let mut query = db
            .prepare(
                "SELECT start_ms,end_ms,text FROM transcript_segments WHERE source_id=?1 ORDER BY start_ms,end_ms,id",
            )
            .map_err(|error| error.to_string())?;
        let rows = query
            .query_map([source_id], |row| {
                Ok(Cue {
                    start_ms: row.get(0)?,
                    end_ms: row.get(1)?,
                    text: row.get(2)?,
                })
            })
            .map_err(|error| error.to_string())?;
        let cues = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        (source_duration_ms, cues)
    };
    let ranked = rank_cues(cues, source_duration_ms);
    let mut db = state.db().map_err(|error| error.to_string())?;
    let tx = db.transaction().map_err(|error| error.to_string())?;
    tx.execute(
        "DELETE FROM candidates WHERE analysis_job_id=?1",
        [job_id],
    )
    .map_err(|error| error.to_string())?;
    for item in ranked {
        tx.execute(
            "INSERT INTO candidates (id,analysis_job_id,source_id,start_ms,end_ms,score,why_watch,hook,context_needed,status,provider,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'proposed',?10,?11)",
            params![
                Uuid::new_v4().to_string(),
                job_id,
                source_id,
                item.start_ms,
                item.end_ms,
                item.score,
                item.why_watch,
                item.hook,
                "Review the footage and surrounding context. Local ranking uses transcript timing and text only; it does not assess visuals or audience demand.",
                PROVIDER,
                crate::now()
            ],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(())
}

fn count_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .count()
}

fn rank_cues(mut cues: Vec<Cue>, source_duration_ms: i64) -> Vec<RankedCandidate> {
    if source_duration_ms < MIN_DURATION_MS {
        return Vec::new();
    }
    // Clamp malformed offsets to the registered source, then discard empty
    // or invalid intervals. Never create a window from silence alone.
    for cue in &mut cues {
        cue.start_ms = cue.start_ms.clamp(0, source_duration_ms);
        cue.end_ms = cue.end_ms.clamp(0, source_duration_ms);
    }
    cues.retain(|cue| cue.end_ms > cue.start_ms && count_words(&cue.text) > 0);
    cues.sort_by(|left, right| {
        left.start_ms
            .cmp(&right.start_ms)
            .then_with(|| left.end_ms.cmp(&right.end_ms))
            .then_with(|| left.text.cmp(&right.text))
    });
    cues.dedup_by(|left, right| {
        left.start_ms == right.start_ms
            && left.end_ms == right.end_ms
            && left.text == right.text
    });

    let word_counts: Vec<usize> = cues.iter().map(|cue| count_words(&cue.text)).collect();
    let mut proposals = Vec::new();
    for (start_index, first) in cues.iter().enumerate() {
        let mut covered_ms: i64 = 0;
        let mut end_ms = first.start_ms;
        let mut words = 0usize;
        // Keep only the best window for each opening cue. This bounds memory
        // even for a multi-hour source. Every scored window starts and ends at
        // an actual transcript segment boundary.
        let mut best: Option<RankedCandidate> = None;
        for (offset, cue) in cues[start_index..]
            .iter()
            .take(MAX_CUES_PER_WINDOW)
            .enumerate()
        {
            if cue.start_ms - end_ms > MAX_GAP_MS {
                break;
            }
            // A short nested cue should not shorten an already covered span.
            let proposed_end = end_ms.max(cue.end_ms);
            let duration_ms = proposed_end - first.start_ms;
            if duration_ms > MAX_DURATION_MS {
                break;
            }
            covered_ms += (cue.end_ms - cue.start_ms.max(end_ms)).max(0);
            end_ms = proposed_end;
            words = words.saturating_add(word_counts[start_index + offset]);
            if duration_ms < MIN_DURATION_MS || words < MIN_WORDS {
                continue;
            }
            let coverage = covered_ms as f64 / duration_ms as f64;
            if coverage < MIN_TRANSCRIPT_COVERAGE {
                continue;
            }
            // Score observable transcript characteristics only: continuity,
            // transcript coverage, a useful editing length and density of words.
            // It deliberately does not assert that a topic will go viral.
            let duration_quality = (1.0
                - (duration_ms - TARGET_DURATION_MS).abs() as f64
                    / TARGET_DURATION_MS as f64)
                .clamp(0.0, 1.0);
            let density = (words as f64 / (duration_ms as f64 / 1000.0) / 1.8).clamp(0.0, 1.0);
            let has_question = first.text.contains('?');
            let clean_end = cue.text.trim_end().chars().last().is_some_and(|last| {
                matches!(last, '.' | '?' | '!' | '。' | '？' | '！')
            });
            let score = (0.45 * coverage
                + 0.25 * duration_quality
                + 0.20 * density
                + if has_question { 0.05 } else { 0.0 }
                + if clean_end { 0.05 } else { 0.0 })
            .clamp(0.0, 1.0);
            let should_replace = match best.as_ref() {
                None => true,
                Some(prior) => {
                    score > prior.score || (score == prior.score && end_ms < prior.end_ms)
                }
            };
            if should_replace {
                best = Some(RankedCandidate {
                    start_ms: first.start_ms,
                    end_ms,
                    score,
                    why_watch: format!(
                        "Local transcript draft: {:.1}s, {words} detected words, {:.0}% transcript coverage{}.",
                        duration_ms as f64 / 1000.0,
                        coverage * 100.0,
                        if has_question {
                            ", opens with a question"
                        } else {
                            ""
                        }
                    ),
                    hook: opening_hook(&first.text),
                });
            }
        }
        if let Some(candidate) = best {
            proposals.push(candidate);
        }
    }

    proposals.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.start_ms.cmp(&right.start_ms))
            .then_with(|| left.end_ms.cmp(&right.end_ms))
    });
    let mut accepted: Vec<RankedCandidate> = Vec::new();
    for candidate in proposals {
        if accepted.iter().any(|prior| {
            candidate.start_ms < prior.end_ms && prior.start_ms < candidate.end_ms
        }) {
            continue;
        }
        accepted.push(candidate);
        if accepted.len() == MAX_CANDIDATES {
            break;
        }
    }
    accepted
}

fn opening_hook(text: &str) -> String {
    // Quote only the opening transcript text (not a generated assertion),
    // and stay below the existing editor's 100-character hook limit.
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let excerpt: String = compact.chars().take(70).collect();
    if excerpt.is_empty() {
        return "Listen to this moment.".into();
    }
    let suffix = if compact.chars().count() > 70 {
        "…"
    } else {
        ""
    };
    format!("“{excerpt}{suffix}”")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start_ms: i64, end_ms: i64, text: &str) -> Cue {
        Cue {
            start_ms,
            end_ms,
            text: text.into(),
        }
    }

    #[test]
    fn ranks_separate_actual_moments_without_overlap() {
        let input = vec![
            cue(0, 12_000, "How does a video become a useful story?"),
            cue(12_000, 26_000, "A clear opening gives viewers important context first."),
            cue(38_000, 50_000, "The next step is to prepare the footage."),
            cue(50_000, 69_000, "Make sure the captions match the words spoken."),
        ];
        let candidates = rank_cues(input.clone(), 70_000);
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates, rank_cues(input, 70_000));
        let mut by_time: Vec<&RankedCandidate> = candidates.iter().collect();
        by_time.sort_by_key(|candidate| candidate.start_ms);
        assert_eq!((by_time[0].start_ms, by_time[0].end_ms), (0, 26_000));
        assert_eq!((by_time[1].start_ms, by_time[1].end_ms), (38_000, 69_000));
        for candidate in candidates {
            assert!((0.0..=1.0).contains(&candidate.score));
            assert!((20_000..=90_000).contains(&(candidate.end_ms - candidate.start_ms)));
            assert!(candidate.hook.chars().count() <= 100);
            assert!(candidate.why_watch.starts_with("Local transcript draft:"));
        }
    }

    #[test]
    fn ignores_sparse_invalid_or_short_transcripts() {
        let input = vec![
            cue(0, 3_000, "This is only a brief introduction."),
            cue(28_000, 32_000, "This is another isolated brief moment."),
            cue(39_000, 39_000, "Invalid interval."),
            cue(42_000, 65_000, " "),
            cue(68_000, 95_000, "Beyond the end."),
        ];
        assert!(rank_cues(input, 65_000).is_empty());
        assert!(rank_cues(Vec::new(), 300_000).is_empty());
        assert!(rank_cues(
            vec![cue(
                0,
                19_000,
                "A very short source cannot produce a twenty second clip.",
            )],
            19_000,
        )
        .is_empty());
    }

    #[test]
    fn accepts_exact_minimum_duration() {
        let input = vec![
            cue(0, 6_000, "How do we prepare our original video for local editing?"),
            cue(6_000, 13_000, "The first step is to inspect the source and its rights."),
            cue(13_000, 20_000, "Then review the captions and listen for mistakes before export."),
        ];
        let candidates = rank_cues(input, 20_000);
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            (candidates[0].start_ms, candidates[0].end_ms),
            (0, 20_000)
        );
    }

    #[test]
    fn limits_count_and_uses_deterministic_ties() {
        let mut input = Vec::new();
        for index in 0..12 {
            let start = index * 36_000;
            input.push(cue(
                start,
                start + 24_000,
                "This is one complete narrated example about preparing an original story.",
            ));
        }
        let mut reversed = input.clone();
        reversed.reverse();
        let forward = rank_cues(input, 450_000);
        assert_eq!(forward.len(), MAX_CANDIDATES);
        assert_eq!(forward, rank_cues(reversed, 450_000));
        assert_eq!(forward[0].start_ms, 0);
        assert_eq!(forward[9].start_ms, 9 * 36_000);
    }

    #[test]
    fn clamps_intervals_and_keeps_hook_unicode_safe() {
        let input = vec![cue(
            -100,
            35_000,
            "Je, unajua namna ya kutengeneza video yenye maelezo? Huu ni mfano wa mwanzo wa makala yenye taarifa muhimu.",
        )];
        let candidates = rank_cues(input, 27_000);
        assert_eq!(candidates.len(), 1);
        assert_eq!((candidates[0].start_ms, candidates[0].end_ms), (0, 27_000));
        assert!(candidates[0].hook.chars().count() <= 100);
        assert!(candidates[0].hook.ends_with("…”"));
    }
}
