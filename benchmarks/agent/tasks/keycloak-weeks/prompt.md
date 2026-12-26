In the definition of a workflow, the `after` value of a step accepts durations such as `30`, `500ms`, `12h`, and `7d`. Make it accept weeks too: `2w` is 14 days. All other settings that are read by the same parser should accept weeks as well. What is accepted today must keep its meaning, and what is not a duration must still be an error. Add a unit test for it.

Make the change in the working tree of the repository. Do not commit.
