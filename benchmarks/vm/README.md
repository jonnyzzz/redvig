# A macOS machine for experiments

Experiments run in a virtual machine on the same Mac, made with [Tart](https://github.com/openai/tart). They see none
of its files, settings, keys, or mounted disk images, and leave nothing behind. For Linux, the agent benchmark uses Docker:
see [../agent](../agent). This is for what needs macOS.

```sh
brew install openai/tools/tart
benchmarks/vm/lab.sh setup                                    # once: about 34 GB to download
benchmarks/vm/lab.sh run bazel-bin/cli/redvig -- './redvig --version'
benchmarks/vm/lab.sh run -o results redvig test.sh -- './test.sh ~/repos/keycloak > ~/out/log'
benchmarks/vm/lab.sh shell                                    # look around in a fresh copy
```

- `setup` makes `redvig-lab`: macOS 27, Claude Code, Codex, ripgrep, and clones of Keycloak and Kubernetes at the commits
  of our benchmarks. [provision.sh](provision.sh) has the list.
- `run` starts a copy of it, puts the files into `~/in`, and runs the command there. With `-o`, it copies `~/out` back.
  Then it deletes the copy, also after a failure. The exit code is that of the command.
- The machine can read only copies of the files that you name. No other directory of the Mac is shared, and no clipboard. The machine has no keys and no accounts. Do not put any into
  `redvig-lab`: every copy would have them.
- The machine reaches the network, as the agents need their model. The address of a model of your own goes into the command,
  not into these files.
- 8 processors and 16 GB by default: `LAB_CPUS`, `LAB_MEMORY` (in MB), and `LAB_DISK` (in GB) change that for `setup`. macOS runs at most
  two macOS machines at a time.
- The disk has 41 GB, about 6 GB of them free. `LAB_DISK` makes it larger, but asks `diskutil` of the Mac, which can hang when its
  disk image service is stuck. Restarting the Mac helps then.
- **Times are of this machine only.** It has fewer processors than the Mac and another disk. Compare runs in it with each
  other, not with the published times. It still shares the processor and the disk of the Mac, so measure while the Mac is idle.
