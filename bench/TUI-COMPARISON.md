# tig-rs compared with tig, lazygit and gitui

Start-up and loading of the commit history, measured on 2026-12-25 with
[`compare-tuis.py`](compare-tuis.py). Diffs, blame, staging and other operations were not
measured.

- **first**: until the commit at `HEAD` is on the screen (gitui: in its log tab)
- **loaded**: until the tool and its git processes stop using the CPU
- **CPU**: CPU time of the tool and its git processes
- **tool**, **total**: peak private memory of the tool alone, and together with the git
  processes running at the same time. Mapped files such as pack files are not counted.

"No graph" is tig with `set main-view-commit-title-graph = no`. gitui never draws a commit
graph, so these rows are the like-for-like comparison with it. lazygit draws one.

## Linux kernel, 1,531,082 commits

| | first | loaded | CPU | tool | total |
|---|---:|---:|---:|---:|---:|
| tig | 13.8 s | 261.7 s | 273.2 s | 2391 MB | 4333 MB |
| **tig-rs** | 13.9 s | 27.2 s | 33.8 s | 308 MB | 2250 MB |
| lazygit | 14.3 s | 20.7 s | 29.6 s | 698 MB | 2641 MB |
| gitui | 0.17 s | 20.0 s | 20.7 s | 120 MB | 120 MB |
| tig, no graph | 0.03 s | 19.6 s | 35.9 s | 324 MB | 717 MB |
| **tig-rs, no graph** | 0.03 s | 17.3 s | 22.6 s | 214 MB | 607 MB |

One run in an 82x24 terminal. Two earlier runs with a predecessor of the script gave the same
picture; the times were up to 15 % longer.

## git.git, 83,404 commits

| | first | loaded | CPU | tool | total |
|---|---:|---:|---:|---:|---:|
| tig | 0.69 s | 5.17 s | 5.60 s | 68.5 MB | 156 MB |
| **tig-rs** | 0.67 s | 1.11 s | 1.50 s | 18.8 MB | 107 MB |
| lazygit | 0.75 s | 1.01 s | 1.50 s | 48.1 MB | 134 MB |
| gitui | 0.14 s | 1.05 s | 1.31 s | 12.1 MB | 12 MB |
| tig, no graph | 0.04 s | 1.03 s | 1.94 s | 18.4 MB | 37 MB |
| **tig-rs, no graph** | 0.04 s | 0.99 s | 1.33 s | 12.5 MB | 31 MB |

Median of 5 runs in a 160x50 terminal.

## Small repository, 110 commits

| | first | CPU | tool |
|---|---:|---:|---:|
| tig | 14 ms | 17 ms | 1.4 MB |
| **tig-rs** | 12 ms | 15 ms | 1.4 MB |
| lazygit | 48 ms | 89 ms | 9.7 MB |
| gitui | 56 ms | 107 ms | 3.8 MB |

Median of 15 runs in a 160x50 terminal.

## Reading the numbers

- With the graph, nothing appears until `git log --topo-order` has walked the whole history;
  git also uses most of the total memory. `git commit-graph write --reachable`, needed once per
  repository, removes the wait: on git.git tig-rs then showed the first commit after 0.04 s
  instead of 0.70 s. None of the repositories above had a commit-graph.
- The size of the terminal hardly matters: loading git.git in tig-rs took 1.1 s at 82x24 and
  1.3 s at 400x109, and the other tools changed as little.
- gitui's README has [a benchmark](https://github.com/gitui-org/gitui#bench) with tig at
  4 m 20 s and gitui at 24 s on the Linux kernel. It dates from 2020, when the kernel had about
  900,000 commits, and compares with the C version of tig, which draws the graph by default.

## Setup

| | |
|---|---|
| Versions | tig-rs 0.1.0, tig `fb7835f` (the commit tig-rs is based on, built with `-O2`), lazygit 0.68.0, gitui 0.28.1, git 2.43.0 |
| Machine | AMD Ryzen 9 5900XT, 16 GB memory, Ubuntu 24.04 on WSL2, files in the page cache |
| Settings | Defaults, except that lazygit does not fetch or look for updates |
| Kernel repository | Commits only (`git clone --filter=tree:0`), with an empty commit and an empty work tree on top |

To repeat it, clone the repositories and run for example:

```sh
echo 'set main-view-commit-title-graph = no' > nograph.tigrc
bench/compare-tuis.py ~/src/git tig=/usr/bin/tig tig-rs=target/release/tig-rs \
  gitui=gitui lazygit=lazygit \
  "tig-rs-nograph=env TIGRC_USER=nograph.tigrc target/release/tig-rs"
```
