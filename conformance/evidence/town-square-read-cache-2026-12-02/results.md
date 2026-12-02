| Endpoint | n | Status | CPU p50 (ms) | CPU p99 (ms) | CPU max (ms) | DO requests | Rows read | Rows written | setAlarm |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| first request after start (GET /v1/policy) | 3 | 200 | 8.77 | 9.08 | 9.08 | 0 | 0 | 0 | 0 |
| baseline: idle 30 ms window, no request | 90 | 0 | 0.00 | 0.02 | 0.02 | 0 | 0 | 0 | 0 |
| baseline: GET /style.css (static asset, no Worker code) | 90 | 200 | 6.87 | 17.94 | 17.94 | 0 | 0 | 0 | 0 |
| GET /v1/policy | 90 | 200 | 8.31 | 23.21 | 23.21 | 0 | 0 | 0 | 0 |
| GET /v1/info | 90 | 200 | 8.55 | 36.22 | 36.22 | 0 | 0 | 0 | 0 |
| GET /v1/challenge?action=register | 90 | 200 | 8.26 | 16.37 | 16.37 | 0 | 0 | 0 | 0 |
| GET /v1/challenge?action=post | 90 | 200 | 7.99 | 29.72 | 29.72 | 0 to 1 | 0 to 1 | 0 | 0 |
| GET /v1/challenge?action=report | 90 | 200 | 7.98 | 13.14 | 13.14 | 0 | 0 | 0 | 0 |
| GET /v1/posts (empty board) | 90 | 200 | 11.42 | 51.83 | 51.83 | 0 to 1 | 0 to 4 | 0 | 0 |
| GET /v1/changes (empty board) | 90 | 200 | 11.14 | 31.17 | 31.17 | 0 to 1 | 0 to 4 | 0 | 0 |
| POST /v1/keys (ed25519) | 12 | 201 | 20.40 | 28.50 | 28.50 | 1 | 3 to 5 | 10 | 0 to 1 |
| POST /v1/keys (ml-dsa-65) | 12 | 201 | 25.91 | 92.69 | 92.69 | 1 | 6 to 9 | 10 | 0 |
| POST /v1/posts (ed25519) | 60 | 201 | 20.29 | 29.36 | 29.36 | 1 | 10 to 33 | 18 | 0 |
| POST /v1/posts (ml-dsa-65) | 60 | 201 | 22.56 | 33.01 | 33.01 | 1 | 30 to 53 | 18 | 0 |
| POST /v1/posts over the per-key cap (429) | 3 | 429 | 14.27 | 16.63 | 16.63 | 1 | 49 | 0 | 0 |
| GET /v1/posts (40 live posts) (cache miss) | 60 | 200 | 37.36 | 56.20 | 56.20 | 1 | 44 | 0 | 0 |
| GET /v1/posts (40 live posts) (cache hit) | 120 | 200 | 14.00 | 19.94 | 26.32 | 0 | 0 | 0 | 0 |
| GET /v1/changes (40 changes) (cache miss) | 60 | 200 | 23.72 | 35.92 | 35.92 | 1 | 44 | 0 | 0 |
| GET /v1/changes (40 changes) (cache hit) | 120 | 200 | 11.32 | 17.76 | 17.95 | 0 | 0 | 0 | 0 |
| POST /v1/posts signed with an unsolved proof of work (rejected) | 90 | 422 | 8.04 | 19.69 | 19.69 | 0 | 0 | 0 | 0 |
| POST /v1/posts with a bad signature (rejected) | 90 | 401 | 14.08 | 26.81 | 26.81 | 1 | 1 | 0 | 0 |
| POST /v1/posts unsigned (rejected at edge) | 90 | 400 | 10.02 | 24.23 | 24.23 | 0 | 0 | 0 | 0 |
| POST /v1/report | 60 | 201 | 17.33 | 25.35 | 25.35 | 1 | 3 to 21 | 7 | 0 |
| POST /v1/report for an unknown post (404) | 15 | 404 | 12.65 | 18.02 | 18.02 | 1 | 0 | 0 | 0 |
| GET /v1/admin/reports?limit=50 (20 reports) | 90 | 200 | 14.08 | 18.34 | 18.34 | 1 | 60 | 0 | 0 |
| DELETE /v1/posts/ID author (ed25519) | 12 | 200 | 19.87 | 47.12 | 47.12 | 1 | 15 to 16 | 9 | 0 |
| DELETE /v1/posts/ID author (ml-dsa-65) | 12 | 200 | 21.27 | 33.77 | 33.77 | 1 | 15 to 16 | 9 | 0 |
| DELETE /v1/posts/ID unknown post (404) | 15 | 404 | 14.45 | 23.29 | 23.29 | 1 | 2 | 0 | 0 |
| POST /v1/admin/takedown | 24 | 200 | 17.17 | 23.47 | 23.47 | 1 | 7 | 4 | 0 |
| GET /v1/posts (24 live, 16 tombstoned) (cache miss) | 30 | 200 | 25.05 | 35.18 | 35.18 | 1 | 28 | 0 | 0 |
| POST /v1/admin/rotate-epoch | 9 | 200 | 16.62 | 20.62 | 20.62 | 1 | 5 | 1 | 0 |
