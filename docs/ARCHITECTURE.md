# Sturm の設計

## 方針

速さと軽さの大半は「何を持たないか」で決まります。Sturm はレンダリングエンジンを同梱せず、OS 標準の WebView を使います。自前のコードは、画面（タブとアドレスバー）、タブの管理、保存、ブロックリストだけです。

## 構成

```
┌──────────────────────────── ウィンドウ (tao) ───────────────────────────┐
│ chrome WebView  : タブ列 + ツールバー（src/ui.html、高さ 76 px）          │
├─────────────────────────────────────────────────────────────────────────┤
│ content WebView : タブごとに 1 つ。アクティブなものだけ表示              │
└─────────────────────────────────────────────────────────────────────────┘
```

- `src/lib.rs` 以下は窓を持たない部分で、すべてユニットテストがあります。
  - `input`: アドレスバーの入力を URL か Google 検索に変換
  - `blocklist`: 広告・トラッカーの一覧、JS シム、WebKit ルールの生成
  - `tabs`: タブの一覧、アクティブ、停止の候補（時刻は引数で受け取る）
  - `store`: ブックマークと履歴（タブ区切りのテキストファイル）
  - `pages`: `sturm://history` と `sturm://bookmarks` の HTML
  - `ui`: chrome へ渡す状態の JSON、ショートカットのスクリプト
- `src/app.rs` はイベントループと WebView の管理です。
- `src/linux.rs` は WebKitGTK 専用の強化（下記）です。

## イベントの流れ

chrome と各ページの WebView は、IPC とコールバックを `UserEvent` に変換してイベントループへ送ります。状態を持つのはイベントループ側の `Browser` だけです。

1. chrome → `Ui("nav|…")` など → `Browser::on_ui`
2. ページ → `Key("…")`（ショートカットのみ）→ `Browser::on_key`
3. ページ → `Title` / `Load` / `OpenTab` → モデルを更新して chrome に `render(state)` を送る

## セキュリティ上の決め事

- ページが送れる IPC は、ショートカット用の固定リスト（`ui::KEY_COMMANDS`）だけです。それ以外は捨てます。
- chrome の WebView は自分のページ以外へ移動できません。
- アドレスバーに入力した `javascript:` や `data:` は検索として扱います。
- 内部ページは HTML エスケープし、`http(s)` 以外の URL はリンクにしません。
- `window.open` と `target=_blank` は新しいタブで開きます。

## タブの停止

背景のタブが一定時間使われないと、その WebView を破棄してメモリを解放します（URL とタイトルは残ります）。タブを選ぶと WebView を作り直して読み込みます。音声を再生中のタブも停止対象になるため、必要なら `STURM_SUSPEND_MINUTES=0` で無効にしてください。

## 広告・トラッカーのブロック

- 全プラットフォーム: すべてのフレームに JS シムを注入し、`fetch`、`XMLHttpRequest`、`sendBeacon`、`src` の設定、後から挿入された要素をブロックします。ページの HTML に最初から書かれたリソースの取得は止められない場合があります。
- Linux: 同じ一覧を WebKit のコンテンツブロッカー（`WebKitUserContentFilter`）にコンパイルして各タブに適用します。ネットワーク層で止まるので、CSS や画像、最初から書かれたスクリプトも対象です。`webkit2gtk` クレートがこの API を包んでいないため、`src/linux.rs` で C の関数を直接呼んでいます（`unsafe` はここだけです）。
- Windows のネットワーク層ブロック（WebView2 の `WebResourceRequested`）は未実装です。

## 内部ページ

`sturm://` というカスタムプロトコルで配信します。WebKitGTK ではプロトコルの登録が WebContext ごとに 1 回なので、Linux では最初のタブだけで登録します。WebView2 は `http://sturm.localhost/…` に書き換えるため、`pages::route` が両方の形を同じ名前に解決します。

## 速さのための選択

- リリースビルド: `opt-level=3`、fat LTO、`codegen-units=1`、`panic=abort`、strip
- 全タブで 1 つの WebContext を共有（Cookie や接続などの状態を共有し、タブごとに環境を作らない）
- 起動直後に、よく開くホストの DNS を別スレッドで解決
- UI は 1 枚の HTML で、フレームワークなし
