# Sturm

とにかく軽くて速いウェブブラウザ。Rust 製。OS 標準の WebView（Windows は WebView2、Linux は WebKitGTK）の上に、必要最小限の画面だけを載せています。

- リリースビルドの実行ファイルは約 1 MB（Linux x86_64、strip 済み）
- 起動ページと新しいタブは Google、検索エンジンも Google
- 対応 OS: Windows（x86_64 / aarch64）、Linux（x86_64 / aarch64）。macOS は対象外
- Windows 7（x86_64 / i686）向けの実験的なビルドもあります → [docs/WINDOWS7.md](docs/WINDOWS7.md)

## 機能

| 機能 | 状態 |
| --- | --- |
| タブ、アドレスバー（URL と検索を兼用）、戻る・進む・再読み込み | ✅ |
| ブックマーク（☆ / Ctrl+D）、履歴（`sturm://bookmarks`、`sturm://history`） | ✅ |
| ページ内検索（Ctrl+F、入力しながら検索、Enter / Shift+Enter で次・前） | ✅ |
| タブの並べ替え（タブを左右にドラッグ） | ✅ |
| セッション復元（前回のタブを開く。選んだタブだけ読み込み、残りは必要になるまで待機） | ✅ |
| メモリ使用量の表示（Sturm と WebView 関連プロセスの合計、ツールバー右側） | ✅ |
| キーボードショートカット（下記） | ✅ |
| 広告・トラッカーのブロック | Linux: ネットワーク層で遮断 + スクリプト層。Windows: WebView2 の名前解決ルールで遮断 + スクリプト層（Windows 実機では未確認） |
| 使っていないタブの自動停止（既定 15 分、メモリを解放） | ✅ |
| よく開くサイトの DNS 先読み | ✅ |
| アドレスバーに入力したホスト名は https で開く（ローカルは http） | ✅ |
| サードパーティ Cookie の既定ブロック | Linux: ✅。Windows: Chromium のスイッチで有効化（Windows 実機では未確認） |
| ダークモード（OS の設定に追従） | ✅ |
| ダウンロード（ダウンロードフォルダへ保存、同名ファイルは上書きせず `名前 (1)` にする、一覧は `sturm://downloads`、「フォルダを開く」と一覧の消去） | ✅ |
| 戻る・進むボタンの無効表示（そのページから戻れない・進めないときは薄く表示） | ✅（表示のみの目安で、ボタンは常に押せます） |

まだ作っていないもの:

- 画像の遅延読み込み: ページが画像を読み込み始めた後からは止められず、あとから `loading=lazy` を付けても効果がありません。DOM に入れる前の画像（プリロードや canvas 用）まで止めてしまい、壊れるサイトが出るため、入れていません。
- ダウンロードの一時停止・再開・中止: 使っている `wry` が、進行中のダウンロードを操作する手段を出していません。

### ショートカット

| キー | 動作 |
| --- | --- |
| Ctrl+T / Ctrl+W | 新しいタブ / タブを閉じる |
| Ctrl+Tab / Ctrl+Shift+Tab | 次 / 前のタブ（Ctrl+PageDown / PageUp も可） |
| Ctrl+L / F6 / Alt+D | アドレスバーへ移動 |
| Ctrl+R / F5 | 再読み込み（読み込み中は停止） |
| Alt+← / Alt+→ | 戻る / 進む |
| Ctrl+D | ブックマークの追加・削除 |
| Ctrl+F | ページ内検索（Esc で閉じる） |
| Ctrl+H / Ctrl+Shift+O / Ctrl+J | 履歴 / ブックマーク一覧 / ダウンロード一覧 |

## 使い方

```
sturm                    # Google を開く
sturm example.com        # https://example.com を開く
sturm rust 入門          # Google で検索する
```

環境変数:

- `STURM_DATA_DIR`: ブックマーク・履歴・Cookie の保存先（既定は Linux: `~/.local/share/sturm`、Windows: `%APPDATA%\Sturm`）
- `STURM_SUSPEND_MINUTES`: 使っていないタブを停止するまでの分数（既定 15、`0` で無効）
- `STURM_TRACE`: 設定すると、内部イベントを標準エラーに出力（デバッグ用）

起動の記録は、データフォルダの `sturm.log` にあります。起動に失敗したときは、原因を書いたメッセージも表示します。

## ビルド

Rust 1.88 以上が必要です。

**Linux**

```
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev   # Debian / Ubuntu
cargo build --release
```

**Windows**

WebView2 ランタイムが必要です（Windows 10/11 には通常入っています）。

```
cargo build --release
```

## テスト

```
cargo test                 # 入力解決、ブロックリスト、タブ、保存、内部ページ、UI 状態
sturm --smoke              # 実際にウィンドウを開き、タブ・内部ページ・停止と復帰・ページ内検索・並べ替え・セッション・メモリ表示を自動確認して終了
```

Linux で画面がない環境では `xvfb-run -a sturm --smoke` を使います。WebKit のサンドボックスが使えない環境では `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1` が必要です（CI で使用）。

## CI

GitHub Actions（`.github/workflows/ci.yml`）が、すべての push と pull request で次を実行します。

| 対象 | 内容 |
| --- | --- |
| Linux x86_64 / aarch64 | ビルド、ユニットテスト、仮想ディスプレイでのスモークテスト |
| Windows x86_64 / aarch64 | ビルド、ユニットテスト、スモークテスト |
| Linux | `cargo fmt --check`、`cargo clippy -D warnings` |
| Windows 7（実験的） | nightly + `build-std` で `x86_64-win7-windows-msvc` と `i686-win7-windows-msvc` をビルド |

`v*` のタグを push すると、4 つのターゲットの zip を GitHub Release に添付します（`release.yml`）。Windows 7 向け（x86_64 / i686）は実験的で、`windows7` ジョブが失敗してもリリースは止まりません。

## 設計

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) を参照してください。

## ライセンス

MIT
