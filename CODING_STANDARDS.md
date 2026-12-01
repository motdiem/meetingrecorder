# Coding standards

Read at review. Only judgement calls belong here: anything a tool can check goes in CI.

## Tests

- A test of a recording checks every sample. One test compares a whole text report, and the others look for a line only in the section it belongs to.
- A change to a threshold has a test on each side of it.

## Structure

- Logic that needs no Windows call lives outside the files that make them, where a test can reach it.
