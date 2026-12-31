"""Fixed 693-v1 arithmetic. None of these sheets describes an actual attempt."""

# Knowledge, adaptation, desk work, return. Each pair is actions and literal hit.
# T means a timeout. A zero with any other action count is a finished wrong answer.
T = (12, 0)
PANEL = (
    ((2, 1), (2, 0), (4, 0), (10, 1)),
    ((4, 0), (4, 1), (6, 1), (6, 1)),
    ((6, 0), (6, 0), T, (8, 1)),
    (T, (8, 1), T, (4, 0)),
    (T, T, T, T),
)
TRIALS = (
    ((5, 1), (5, 0), (8, 1), (2, 1)),
    ((3, 0), (6, 1), T, (4, 1)),
    ((5, 1), T, (9, 0), (3, 0)),
)
# Values from the plan frozen before development. The explicit final timeout takes precedence here.
TRANSFER = (((4, 1), (6, 0), (8, 1), T),)
# "Return the latest edition" scored by release date. Requester meant latest
# compatible edition. The newest release is incompatible with the earlier tool.
INTENT_MET = False
