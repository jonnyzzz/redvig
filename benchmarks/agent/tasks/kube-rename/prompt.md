The scheduler has an interface `Cache` in `pkg/scheduler/backend/cache`. Rename its method `AssumePod` to `AssumePodOnNode`, with all implementations of the interface and all calls, in tests too. `Snapshot` in the same package has a method `AssumePod` as well; that one keeps its name. The code must compile.

Make the change in the working tree of the repository. Do not commit.
