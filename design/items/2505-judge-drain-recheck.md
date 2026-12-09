The judge drain rechecks an item before judging it

drain_one now asks the store whether the item still waits just before load_item and the judge call, and counts it as skipped if not. The check after a deferral stays, since a reviewer can also rule during the call. Cost is one indexed read per item.
