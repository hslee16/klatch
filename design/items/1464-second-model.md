Sonnet 5.5 is the second model and its cost ratio is weighted by a recorded token mix (#1464; no schema change; 2026-12-17).
The owner chose `claude-sonnet-5-5`, for which the provider lists no dated form. Its input, output and cache write prices are
twice Haiku 4.5's but its cache read price is equal, so no single price ratio exists and the cost tool would have refused it.

    The ratio is the cost of the token totals of the 160 recorded Haiku 4.5 runs on the new model over their cost on Haiku 4.5
    (1.45), times the newer tokenizer's 1.3. The totals sit in `cost_model.json` because the records are local only. Cache reads
    are most of the tokens, so the figure rests on the new model reading its cache as much as Haiku did and writing no more
    output; thinking output could push it towards the ratio 2. A model with uneven prices and no weighable mix is still refused.
    The `sonnet` price row now means 5.5 and `sonnet-4` keeps the old prices. Opus is not decided and its row is unchanged.
