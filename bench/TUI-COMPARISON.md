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

## With the commit-graph cache

What `set commit-graph-cache = yes` changes once the cache exists, measured on 2026-12-26 with
the faster graph rendering that the results above lack. The machine was slower that day, so gitui
was measured again; compare within this table only.

| | first | loaded | CPU | tool | total |
|---|---:|---:|---:|---:|---:|
| **Linux kernel** | | | | | |
| tig-rs | 15.7 s | 27.7 s | 35.4 s | 308 MB | 2250 MB |
| tig-rs, cache | 0.05 s | 20.7 s | 35.2 s | 308 MB | 589 MB |
| tig-rs, no graph | 0.04 s | 19.4 s | 25.4 s | 214 MB | 607 MB |
| tig-rs, no graph, cache | 0.04 s | 19.6 s | 25.6 s | 214 MB | 488 MB |
| gitui | 0.18 s | 21.0 s | 21.8 s | 120 MB | 120 MB |
| **git.git** | | | | | |
| tig-rs | 0.77 s | 1.24 s | 1.66 s | 18.9 MB | 107 MB |
| tig-rs, cache | 0.05 s | 1.11 s | 1.90 s | 18.9 MB | 32 MB |
| tig-rs, no graph | 0.04 s | 1.11 s | 1.46 s | 12.5 MB | 31 MB |
| tig-rs, no graph, cache | 0.05 s | 1.10 s | 1.52 s | 12.5 MB | 25 MB |
| gitui | 0.16 s | 1.16 s | 1.44 s | 12.1 MB | 12 MB |

Median of 2 runs for the kernel (82x24) and of 5 for git.git (160x50). Writing the cache is not
included: once per repository, it takes about 17 s, 1.4 GB of memory and 88 MB of disk space for
the kernel, and 0.7 s, 75 MB and 5 MB for git.git. Adding a commit later takes 0.03 s.

## With the built-in history reader

What `set history-reader = builtin` changes, measured on 2026-12-26; compare within this table only.

| | first | loaded | CPU | tool | total |
|---|---:|---:|---:|---:|---:|
| **Linux kernel** | | | | | |
| tig-rs | 13.2 s | 23.1 s | 29.7 s | 308 MB | 2275 MB |
| tig-rs, built-in reader | 1.8 s | 10.9 s | 30.5 s | 308 MB | 425 MB |
| tig-rs, cache | 0.036 s | 16.9 s | 30.0 s | 308 MB | 601 MB |
| tig-rs, built-in reader, cache | 0.044 s | 9.3 s | 21.0 s | 308 MB | 334 MB |
| gitui | 0.18 s | 18.6 s | 19.1 s | 120 MB | 120 MB |
| **git.git** | | | | | |
| tig-rs | 0.68 s | 1.13 s | 1.53 s | 19.0 MB | 108 MB |
| tig-rs, built-in reader | 0.17 s | 0.58 s | 1.63 s | 18.9 MB | 42 MB |
| tig-rs, cache | 0.04 s | 0.95 s | 1.64 s | 18.9 MB | 33 MB |
| tig-rs, built-in reader, cache | 0.04 s | 0.45 s | 1.09 s | 19.0 MB | 33 MB |
| gitui | 0.14 s | 1.07 s | 1.32 s | 12.1 MB | 12 MB |

Linux kernel: 2 runs in an 82x24 terminal. git.git: 7 runs in a 160x50 terminal. In 40 more
alternating runs, the kernel's first commit was there 2.7 ms sooner with the built-in reader and
the cache than with the cache alone. In a repository with 50 commits the difference is within
0.1 ms.

## Reading the numbers

- With the graph, nothing appears until `git log --topo-order` has walked the whole history;
  git also uses most of the total memory. A commit-graph removes the wait, whether tig keeps it
  in its cache or `git commit-graph write --reachable` puts it into the repository. The
  repositories had none, except where the cache is mentioned.
- The size of the terminal hardly matters: loading git.git in tig-rs took 1.1 s at 82x24 and
  1.3 s at 400x109, and the other tools changed as little.
- gitui's README has [a benchmark](https://github.com/gitui-org/gitui#bench) with tig at
  4 m 20 s and gitui at 24 s on the Linux kernel. It dates from 2020, when the kernel had about
  900,000 commits, and compares with the C version of tig, which draws the graph by default.

## Setup

| | |
|---|---|
| Versions | tig-rs before 0.2.0, tig `fb7835f` (the commit tig-rs is based on, built with `-O2`), lazygit 0.68.0, gitui 0.28.1, git 2.43.0 |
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
