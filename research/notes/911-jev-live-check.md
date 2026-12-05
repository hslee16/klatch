Jev adapter live check 3: score, box, images, usage and error shapes against the real API (2026-12-03, tickets #911 and #918)

Question: do the Jev adapter's assumptions (klatch::jev, #898) hold on the real API for the items left open by the two
earlier live runs (2026-11-19)? Owner approval 2026-12-03: at most 1 USD, the key from Doppler (governingdocs, dev_alex,
secret TYPESAFE_API_KEY, the only secret with a Jev or TypeSafe name), passed to one command through the environment.

Method: the `#[ignore]`d live test `jev::http::live::jev_live_all` (proto/klatch/src/jev/http/live.rs), run through the
real pinned transport (host pin, no proxy, rustls), with an isolated HOME and KLATCH_HOME in a temp directory, synthetic
text and a generated red-square PNG only. The test records only statuses, error types, retry-hint shapes and the
STRUCTURE of each reply (strings and numbers replaced by their type; only `usage` keeps its token counts, and the
public listing fields `name` and `release_date`). No body, header value or message text is kept, and each reply was
checked for the key text (never present). A shape probe was added to the test for this run (`live_shapes`); the burst
is now opt-in (`KLATCH_JEV_LIVE_BURST`) so a run does not hammer the API.

Spend: about 40 small requests in three runs, under 45,000 input tokens in total, far below the 1 USD cap (the replies
carry token counts but no price, so the dollar figure is bounded by the token count at any plausible rate, not read).

### Results by checklist item

- Models list (`GET /v1/models`): 200, two entries. DIFFERENT from the adapter: `release_date` is an RFC 3339 timestamp
  (`2026-10-22T02:00:00+00:00`), not `YYYY-MM-DD`. The strict parser refused the real listing, so `list_models` and
  `check_model` failed on every real call. Fixed (the parser accepts a date or an RFC 3339 timestamp; fixture updated).
- Choice, noul: pass. `answers.<id>` is `{type, choice, confidence, probabilities:{option:num}}` and `{type, noul}`.
- Score: pass. Reply `{type:"score", score, confidence, legend:{"0":str,"1":str,"2":str}, probabilities:{"0":num,...}}`:
  the legend and the probabilities are objects keyed by the level index as a string; the adapter's parser read them and
  the score was inside the scale. Legend echo: the legend has one entry per criterion (3 for 3). Score against the
  probability weighted average: not compared (probabilities are not recorded as values here).
- Box: pass. `{type:"box", box:{top,bottom,left,right}, confidence:num}`; confidence was present (a null confidence was
  not seen; the parser keeps handling it). Sending `TypeSafe-Danger-Zone-Images: true` with a multipart request worked.
  Edge order of the real reply: top, bottom, left, right, as parsed.
- Images: pass in state (multipart), in instructions (multipart), in criteria (multipart) and as base64 JSON in state;
  all 200. Token cost of a 320 by 320 PNG: 582 input tokens with the image against 288 without (the same question), so
  about 294 tokens. What the API rejects that the local checks accept (re-encoded size, progressive JPEG): not observed
  (not probed: it needs an oversized or progressive file, and spending on rejects was not worth it).
- Usage: `usage:{input_tokens:int, output_tokens:int}`, exactly as the adapter parses it. Present on every 200.
- Error bodies seen: 401 `{detail:{error_type:"authentication_error", message}}` on a bad key (models and systemone);
  400 `{detail:{error_type:"api_usage_error", message}}` for an unknown model; 422 for an empty `questions` object with
  an EMPTY body (0 bytes) this time, so the echo seen on 2026-11-19 depends on the kind of fault. No retry hints on the
  4xx replies. The adapter's handling (status and `error_type` only) matches.
- 429 and 529 bodies, `Retry-After` or `retry-after-ms`: NOT observed. No burst was run (the earlier 40 sequential
  requests never produced a 429, and forcing one by hammering was ruled out).
- Key echo: the key text appeared in no reply (200, 400, 401, 422) of this run.
- Non-Latin text bound: 4,000 CJK characters cost 4,299 input tokens (about 1.07 per character) against 942 for 3,996
  Latin characters ("hello " repeated, about 0.24 per character). The 40,000 character default bound is therefore about
  43,000 tokens for CJK and about 9,500 for English-like text, both far below the 100,000 characters (18,799 tokens)
  seen to work on 2026-11-19 and below the context limit.
- Confidence threshold: the judge question on a made-up message answered with confidence above 0.8 (the configured
  threshold); the value itself is not recorded. A sensible threshold needs the labelled eval (#922, #923), not this check.

### Differences from the adapter's assumptions

1. `release_date` of a model is an RFC 3339 timestamp (fixed in `jev/models.rs`, test first).
2. The bad-key live call in the test had no label gate and was refused locally (a test bug, fixed; the 401 on
   `/v1/systemone` is now seen).

Everything else in the answer shapes (choice, noul, score, box, usage) and the error shapes seen matched.

### Not observed

429 and 529 bodies and retry hints; a null box confidence; API-side image rejects; score against the weighted average;
what a 413 or 415 body looks like.
