| Endpoint | n | Status | CPU p50 (ms) | CPU p99 (ms) | CPU max (ms) | DO requests | Rows read | Rows written | setAlarm |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| first request after start (GET /v1/policy) | 3 | 200 | 14.82 | 16.44 | 16.44 | 0 | 0 | 0 | 0 |
| baseline: idle 30 ms window, no request | 90 | 0 | 0.00 | 0.57 | 0.57 | 0 | 0 | 0 | 0 |
| baseline: GET /style.css (static asset, no Worker code) | 90 | 200 | 10.37 | 21.93 | 21.93 | 0 | 0 | 0 | 0 |
| GET /v1/policy | 90 | 200 | 12.36 | 66.14 | 66.14 | 0 | 0 | 0 | 0 |
| GET /v1/info | 90 | 200 | 12.26 | 85.01 | 85.01 | 0 to 1 | 0 to 1 | 0 | 0 |
| GET /v1/challenge?action=register | 90 | 200 | 12.38 | 41.39 | 41.39 | 0 to 1 | 0 to 1 | 0 | 0 |
| GET /v1/challenge?action=post | 90 | 200 | 12.22 | 40.98 | 40.98 | 0 to 1 | 0 to 1 | 0 | 0 |
| GET /v1/challenge?action=report | 90 | 200 | 11.67 | 18.07 | 18.07 | 0 | 0 | 0 | 0 |
| GET /v1/posts (empty board) | 90 | 200 | 21.18 | 83.76 | 83.76 | 1 | 4 | 0 | 0 |
| GET /v1/changes (empty board) | 90 | 200 | 21.21 | 56.50 | 56.50 | 1 | 4 | 0 | 0 |
| POST /v1/keys (ed25519) | 12 | 201 | 26.25 | 38.28 | 38.28 | 1 | 3 to 5 | 10 | 0 to 1 |
| POST /v1/keys (ml-dsa-65) | 12 | 201 | 31.93 | 37.10 | 37.10 | 1 | 6 to 9 | 10 | 0 |
| POST /v1/posts (ed25519) | 60 | 201 | 28.55 | 46.94 | 46.94 | 1 | 10 to 33 | 17 | 0 |
| POST /v1/posts (ml-dsa-65) | 60 | 201 | 31.06 | 47.67 | 47.67 | 1 | 30 to 53 | 17 | 0 |
| POST /v1/posts over the per-key cap (429) | 3 | 429 | 23.59 | 24.13 | 24.13 | 1 | 49 | 0 | 0 |
| GET /v1/posts?limit=50 (40 live posts) | 90 | 200 | 27.25 | 59.11 | 59.11 | 1 | 44 | 0 | 0 |
| GET /v1/changes?limit=100 (40 changes) | 90 | 200 | 21.18 | 37.54 | 37.54 | 1 | 44 | 0 | 0 |
| POST /v1/posts signed with an unsolved proof of work (rejected) | 90 | 422 | 12.83 | 35.06 | 35.06 | 0 | 0 | 0 | 0 |
| POST /v1/posts with a bad signature (rejected) | 90 | 401 | 21.11 | 34.98 | 34.98 | 1 | 1 | 0 | 0 |
| POST /v1/posts unsigned (rejected at edge) | 90 | 400 | 15.20 | 25.17 | 25.17 | 0 | 0 | 0 | 0 |
| POST /v1/report | 60 | 201 | 24.13 | 60.43 | 60.43 | 1 | 3 to 21 | 7 | 0 |
| POST /v1/report for an unknown post (404) | 15 | 404 | 20.88 | 28.38 | 28.38 | 1 | 0 | 0 | 0 |
| GET /v1/admin/reports?limit=50 (20 reports) | 90 | 200 | 21.41 | 783.43 | 783.43 | 1 | 60 | 0 | 0 |
| DELETE /v1/posts/ID author (ed25519) | 12 | 200 | 27.60 | 44.05 | 44.05 | 1 | 15 to 16 | 9 | 0 |
| DELETE /v1/posts/ID author (ml-dsa-65) | 12 | 200 | 29.22 | 38.21 | 38.21 | 1 | 15 to 16 | 9 | 0 |
| DELETE /v1/posts/ID unknown post (404) | 15 | 404 | 22.19 | 29.50 | 29.50 | 1 | 2 | 0 | 0 |
| POST /v1/admin/takedown | 24 | 200 | 23.43 | 27.32 | 27.32 | 1 | 7 | 4 | 0 |
| POST /v1/admin/rotate-epoch | 9 | 200 | 22.88 | 26.91 | 26.91 | 1 | 5 | 1 | 0 |
