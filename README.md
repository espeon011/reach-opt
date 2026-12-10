# reach-opt

『ビジネス課題を解決する技術』5 章の番組選択問題を貪欲法と [RPID](https://crates.io/crates/rpid) で解く. 比較用に, 深さ優先の分枝限定法も入れている.

解説記事 → https://zenn.dev/espeon011/articles/b251dc09d8536c

## 実行

```sh
git clone --recursive https://github.com/espeon011/reach-opt.git
```

```sh
cargo run --release
```

NixOS なら

```sh
nix run .
```

| オプション | 内容 | デフォルト |
|---|---|---|
| `--reach` | 個人ごとの CM 接触データ (parquet) | `./mathematical_modeling_book/data/ch05/individual_reach.parquet` |
| `--costs` | 予算と番組ごとのコスト (JSON) | `./data/costs_k10.json` |
| `--method` | `rpid`, `greedy` (貪欲法), `dfs` (深さ優先の分枝限定法) | `rpid` |
| `--threads` | スレッド数 (RPID と dfs) | 論理コア数 |
| `--timelimit` | 制限時間 [秒] (RPID と dfs) | 60 |
| `-v` | ソルバーのログを出す (RPID のみ) | |

## 出力の例

```sh
cargo run --release
```

```
method   : rpid
reach    : 0.491448
bound    : 0.491448
optimal  : true
cost     : 5000 / 5000
time     : 0.436s
expanded : 62633
programs : [5, 26, 32, 33, 44, 50, 61, 74, 76, 112]
```

- `reach`: 選んだ番組の合算ユニークリーチ
- `bound`: 上界
- `optimal`: 最適性を証明できたか
- `programs`: 選んだ番組の番号

## ファイル構成

```
src/
├── main.rs          コマンドライン引数の処理
├── instance.rs      インスタンスの読み込みとリーチの計算
├── model_dfs.rs     深さ優先の分枝限定法
├── model_greedy.rs  貪欲法
├── model_rpid.rs    RPID のモデル
└── solution.rs      解の表示
data/                追加のインスタンスとコスト設定
mathematical_modeling_book/  教科書のリポジトリ (submodule)
```

## データ

問題インスタンスは parquet, 予算とコストは JSON で指定する.

| ファイル | 内容 |
|---|---|
| `mathematical_modeling_book/data/ch05/individual_reach.parquet` | 教科書の接触データ (4,549 人・113 番組) |
| `data/greedy_hard.parquet` | 貪欲法が苦手な接触データ (4,549 人・113 番組). 視聴者が互いに重ならない 10 番組が最適解になるように作ったもの |
| `data/costs_k03.json` 〜 `data/costs_k20.json` | 全番組 500, 予算 500 × K (K 本選ぶ問題). `costs_k10.json` が教科書の設定 |
| `data/costs_by_reach.json` | コストをその番組だけのリーチに比例させたもの (100〜1,200). 予算 5,000 |
| `data/costs_by_reach_noisy.json` | `costs_by_reach.json` のコストにノイズを掛けたもの (100〜1,500). 予算 5,000 |
| `data/costs_adversarial.json` | その番組だけのリーチが小さい 8 番組を 50, ほかを 2,500 にしたもの. 予算 5,000 |

コストファイルの形式: `{"budget": 予算, "costs": [番組 1 のコスト, 番組 2 のコスト, ...]}`
