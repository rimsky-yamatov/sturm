# Windows 7 版

**実験的です。この版は、作った環境（Linux）では動作を確認できていません。** ビルドは GitHub Actions の `windows7` ジョブで行い、結果は Actions のログで確認してください。ジョブが失敗しても、他のビルドには影響しません。

## 前提

Windows 7 では、通常の Sturm（Rust の標準ターゲット）は動きません。次の 2 つが必要です。

1. **Windows 7 向けのビルド**: Rust は `x86_64-win7-windows-msvc` と `i686-win7-windows-msvc` を Tier 3 のターゲットとして持っています。nightly と `-Z build-std` が必要で、CI がそれでビルドします（`.github/workflows/ci.yml` の `windows7`）。C ランタイムは静的にリンクするので、Visual C++ の再頒布可能パッケージは要りません。
2. **WebView2 ランタイム 109**: Windows 7 / 8 / 8.1 に対応した最後の系統です。通常のインストーラーは Windows 7 に入れられないため、Microsoft の WebView2 ダウンロードページから **Fixed Version の 109 系**（x64 または x86）を取得し、展開して使います。

## 手順

1. Windows 7 SP1 に、SHA-2 対応の更新（KB4474419）とサービススタック更新（KB4490628）を入れる。
2. リリースの `sturm-<版>-windows7-x86_64.zip`（32 ビットなら `i686`）を展開する。
3. Microsoft の WebView2 ダウンロードページから、**Fixed Version の 109 系**の `.cab`（`sturm.exe` と同じ x64 または x86）をダウンロードする。
4. `sturm.exe` と同じフォルダで、コマンドプロンプトから `.cab` を展開する。

   ```
   mkdir webview2
   expand -F:* Microsoft.WebView2.FixedVersionRuntime.<版>.x64.cab webview2
   ```

   `Microsoft.WebView2.FixedVersionRuntime.…` というフォルダが `webview2` の中にできます。`msedgewebview2.exe` が `webview2` フォルダの直下か、その 1 つ下のフォルダにあれば、`sturm.exe` が自動で見つけて使います。

   ```
   sturm.exe
   sturm-win7.bat
   webview2\
     Microsoft.WebView2.FixedVersionRuntime.<版>.x64\
       msedgewebview2.exe
       ...
   ```
5. `sturm.exe` を実行する。`sturm-win7.bat` から起動しても同じです（`webview2` の直下に `msedgewebview2.exe` があるときの確認付き）。

## 起動できないとき

1. 起動に失敗すると、原因を書いたメッセージが出ます。`HRESULT(0x80070002)`（指定されたファイルが見つかりません）は、WebView2 ランタイムが見つからないという意味です。上の手順 3〜4 でランタイム 109 を `sturm.exe` の隣の `webview2` フォルダに展開してください。
2. ランタイムを置いたのに同じメッセージが出るときは、`sturm.log` の `using the WebView2 runtime in …` の行を見てください。その行がなければ、`msedgewebview2.exe` が見つかっていません。
3. `%APPDATA%\Sturm\sturm.log` に、起動の進み具合が 1 行ずつ残ります。最後の行が、どこまで進んだかを示します。
   - `browser chrome created` まで出ていれば、WebView2 は動いています。
   - `creating the browser chrome (WebView)` が最後なら、WebView2 ランタイム 109 が見つからないか、起動できていません。`webview2` フォルダに `msedgewebview2.exe` があるか、32 ビット版と 64 ビット版（`sturm.exe` と同じ側）が合っているか確認してください。
4. それでもメッセージなしで落ちるときは、イベントビューアー →「Windows ログ」→「アプリケーション」の「Application Error」の内容（障害のあるモジュール名と例外コード）を issue に貼ってください。

## 注意

- Windows 7 は Microsoft のサポートが終了していて、WebView2 109 も更新されません。**既知の脆弱性が修正されないまま使うことになります。** 信頼できないサイトを開く用途には向きません。
- 新しい Web 標準に対応していないサイトが出ます。
- Windows 7 で動かすには、依存するクレート（`tao`、`wry`、`windows`）が Windows 7 にない API を呼んでいないことが必要です。ビルドが通っても、実行時に失敗する可能性があります。その場合は、ログを添えて issue にしてください。
- 起動引数の `--test-third-party-cookie-phaseout` は、109 では無視される可能性があります（その場合、サードパーティ Cookie のブロックは効きません）。広告・トラッカーのブロック（`--host-resolver-rules`）は 109 でも使えます。
