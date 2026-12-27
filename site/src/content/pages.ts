// Page registry for the marketing site.
//
// `pages.generated.ts` (produced by scripts/extract-bodies.mjs) owns the English
// bodies + page metadata. This file layers optional per-locale body/meta/TOC
// overrides on top: when a page has no translation for the active locale, the
// route falls back to English (see `resolveBody`/`resolveToc`).
//
// To add a translation: drop the fragment at `bodies/<locale>/<key>.html`, add
// the import + entry to `bodyOverrides` (and `metaOverrides` for the localized
// <title>/description), and add the locale's TOC fragments to `tocOverrides`.
// Pages without a translation fall back to English at render time, so locales
// can ship wave by wave.
import { PAGES_BASE, SIDEBAR_SECTIONS, type PageEntry } from './pages.generated';
import type { Locale } from '../i18n';
import installationZh from './bodies/zh/installation.html?raw';
import quickStartZh from './bodies/zh/quick-start.html?raw';
import coreConceptsZh from './bodies/zh/core-concepts.html?raw';
import scanningRealSessionsZh from './bodies/zh/scanning-real-sessions.html?raw';
import browsingAndFilteringZh from './bodies/zh/browsing-and-filtering.html?raw';
import searchingZh from './bodies/zh/searching.html?raw';
import inspectingASessionZh from './bodies/zh/inspecting-a-session.html?raw';
import tagsNotesAndDiffsZh from './bodies/zh/tags-notes-and-diffs.html?raw';
import exportingZh from './bodies/zh/exporting.html?raw';
import gitAutomationZh from './bodies/zh/git-automation.html?raw';
import configurationZh from './bodies/zh/configuration.html?raw';
import terminalUiZh from './bodies/zh/terminal-ui.html?raw';
import webViewZh from './bodies/zh/web-viewer.html?raw';
import cliReferenceZh from './bodies/zh/cli-reference.html?raw';
import jsonOutputAndExitCodesZh from './bodies/zh/json-output-and-exit-codes.html?raw';
import privacyAndRedactionZh from './bodies/zh/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingZh from './bodies/zh/recovery-and-troubleshooting.html?raw';
import developmentZh from './bodies/zh/development.html?raw';
import faqZh from './bodies/zh/faq.html?raw';
import homeZh from './bodies/zh/home.html?raw';
import docsIndexZh from './bodies/zh/docs-index.html?raw';
// zh-Hant (wave 2) — converted from the zh bodies with OpenCC (s2tw) + TW terminology.
import installationZhHant from './bodies/zh-Hant/installation.html?raw';
import quickStartZhHant from './bodies/zh-Hant/quick-start.html?raw';
import coreConceptsZhHant from './bodies/zh-Hant/core-concepts.html?raw';
import scanningRealSessionsZhHant from './bodies/zh-Hant/scanning-real-sessions.html?raw';
import browsingAndFilteringZhHant from './bodies/zh-Hant/browsing-and-filtering.html?raw';
import searchingZhHant from './bodies/zh-Hant/searching.html?raw';
import inspectingASessionZhHant from './bodies/zh-Hant/inspecting-a-session.html?raw';
import tagsNotesAndDiffsZhHant from './bodies/zh-Hant/tags-notes-and-diffs.html?raw';
import exportingZhHant from './bodies/zh-Hant/exporting.html?raw';
import gitAutomationZhHant from './bodies/zh-Hant/git-automation.html?raw';
import configurationZhHant from './bodies/zh-Hant/configuration.html?raw';
import terminalUiZhHant from './bodies/zh-Hant/terminal-ui.html?raw';
import webViewZhHant from './bodies/zh-Hant/web-viewer.html?raw';
import cliReferenceZhHant from './bodies/zh-Hant/cli-reference.html?raw';
import jsonOutputAndExitCodesZhHant from './bodies/zh-Hant/json-output-and-exit-codes.html?raw';
import privacyAndRedactionZhHant from './bodies/zh-Hant/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingZhHant from './bodies/zh-Hant/recovery-and-troubleshooting.html?raw';
import developmentZhHant from './bodies/zh-Hant/development.html?raw';
import faqZhHant from './bodies/zh-Hant/faq.html?raw';
import homeZhHant from './bodies/zh-Hant/home.html?raw';
import docsIndexZhHant from './bodies/zh-Hant/docs-index.html?raw';
// ja (wave 2) — fully translated: marketing, docs index, and all docs pages.
import homeJa from './bodies/ja/home.html?raw';
import docsIndexJa from './bodies/ja/docs-index.html?raw';
import installationJa from './bodies/ja/installation.html?raw';
import quickStartJa from './bodies/ja/quick-start.html?raw';
import coreConceptsJa from './bodies/ja/core-concepts.html?raw';
import scanningRealSessionsJa from './bodies/ja/scanning-real-sessions.html?raw';
import browsingAndFilteringJa from './bodies/ja/browsing-and-filtering.html?raw';
import searchingJa from './bodies/ja/searching.html?raw';
import inspectingASessionJa from './bodies/ja/inspecting-a-session.html?raw';
import tagsNotesAndDiffsJa from './bodies/ja/tags-notes-and-diffs.html?raw';
import exportingJa from './bodies/ja/exporting.html?raw';
import gitAutomationJa from './bodies/ja/git-automation.html?raw';
import configurationJa from './bodies/ja/configuration.html?raw';
import terminalUiJa from './bodies/ja/terminal-ui.html?raw';
import webViewJa from './bodies/ja/web-viewer.html?raw';
import cliReferenceJa from './bodies/ja/cli-reference.html?raw';
import jsonOutputAndExitCodesJa from './bodies/ja/json-output-and-exit-codes.html?raw';
import privacyAndRedactionJa from './bodies/ja/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingJa from './bodies/ja/recovery-and-troubleshooting.html?raw';
import developmentJa from './bodies/ja/development.html?raw';
import faqJa from './bodies/ja/faq.html?raw';
// ko (wave 2) — home + docs index translated; docs pages still fall back to English.
import homeKo from './bodies/ko/home.html?raw';
import docsIndexKo from './bodies/ko/docs-index.html?raw';
import docTocZh from './tos/zh/doc.toc.html?raw';
import docsIndexTocZh from './tos/zh/docs-index.toc.html?raw';
import docTocZhHant from './tos/zh-Hant/doc.toc.html?raw';
import docsIndexTocZhHant from './tos/zh-Hant/docs-index.toc.html?raw';
import docTocJa from './tos/ja/doc.toc.html?raw';
import docsIndexTocJa from './tos/ja/docs-index.toc.html?raw';
import docTocKo from './tos/ko/doc.toc.html?raw';
import docsIndexTocKo from './tos/ko/docs-index.toc.html?raw';

// Per-locale body overrides: page key → locale → fragment. Only translated pages
// appear here; everything else falls back to English at render time.
const bodyOverrides: Record<string, Partial<Record<Locale, string>>> = {
  home: { zh: homeZh, 'zh-Hant': homeZhHant, ja: homeJa, ko: homeKo },
  'docs-index': { zh: docsIndexZh, 'zh-Hant': docsIndexZhHant, ja: docsIndexJa, ko: docsIndexKo },
  installation: { zh: installationZh, 'zh-Hant': installationZhHant, ja: installationJa },
  'quick-start': { zh: quickStartZh, 'zh-Hant': quickStartZhHant, ja: quickStartJa },
  'core-concepts': { zh: coreConceptsZh, 'zh-Hant': coreConceptsZhHant, ja: coreConceptsJa },
  'scanning-real-sessions': { zh: scanningRealSessionsZh, 'zh-Hant': scanningRealSessionsZhHant, ja: scanningRealSessionsJa },
  'browsing-and-filtering': { zh: browsingAndFilteringZh, 'zh-Hant': browsingAndFilteringZhHant, ja: browsingAndFilteringJa },
  searching: { zh: searchingZh, 'zh-Hant': searchingZhHant, ja: searchingJa },
  'inspecting-a-session': { zh: inspectingASessionZh, 'zh-Hant': inspectingASessionZhHant, ja: inspectingASessionJa },
  'tags-notes-and-diffs': { zh: tagsNotesAndDiffsZh, 'zh-Hant': tagsNotesAndDiffsZhHant, ja: tagsNotesAndDiffsJa },
  exporting: { zh: exportingZh, 'zh-Hant': exportingZhHant, ja: exportingJa },
  'git-automation': { zh: gitAutomationZh, 'zh-Hant': gitAutomationZhHant, ja: gitAutomationJa },
  configuration: { zh: configurationZh, 'zh-Hant': configurationZhHant, ja: configurationJa },
  'terminal-ui': { zh: terminalUiZh, 'zh-Hant': terminalUiZhHant, ja: terminalUiJa },
  'web-viewer': { zh: webViewZh, 'zh-Hant': webViewZhHant, ja: webViewJa },
  'cli-reference': { zh: cliReferenceZh, 'zh-Hant': cliReferenceZhHant, ja: cliReferenceJa },
  'json-output-and-exit-codes': { zh: jsonOutputAndExitCodesZh, 'zh-Hant': jsonOutputAndExitCodesZhHant, ja: jsonOutputAndExitCodesJa },
  'privacy-and-redaction': { zh: privacyAndRedactionZh, 'zh-Hant': privacyAndRedactionZhHant, ja: privacyAndRedactionJa },
  'recovery-and-troubleshooting': { zh: recoveryAndTroubleshootingZh, 'zh-Hant': recoveryAndTroubleshootingZhHant, ja: recoveryAndTroubleshootingJa },
  development: { zh: developmentZh, 'zh-Hant': developmentZhHant, ja: developmentJa },
  faq: { zh: faqZh, 'zh-Hant': faqZhHant, ja: faqJa },
};

// Per-locale docs TOC asides, keyed by page kind. The docs-index TOC lists the
// section anchors; individual doc pages build their TOC list client-side from
// headings, so their fragment only carries the localized "On this page" label.
const tocOverrides: Partial<Record<'doc' | 'docs-index', Partial<Record<Locale, string>>>> = {
  'docs-index': {
    zh: docsIndexTocZh,
    'zh-Hant': docsIndexTocZhHant,
    ja: docsIndexTocJa,
    ko: docsIndexTocKo,
  },
  doc: { zh: docTocZh, 'zh-Hant': docTocZhHant, ja: docTocJa, ko: docTocKo },
};

// Per-locale <title>/meta-description overrides. The home <title> comes from the
// i18n catalog (meta.homeTitle), so it is not listed here.
const metaOverrides: Record<string, Partial<Record<Locale, { title?: string; description?: string }>>> = {
  home: {
    zh: {
      description:
        '面向 AI 编程 Agent 会话的开源 CLI 与 Git 原生归档。归档、脱敏并全文搜索来自 Claude Code、Codex、PiG 等工具的历史。',
    },
    'zh-Hant': {
      description:
        '面向 AI 編程 Agent 會話的開源 CLI 與 Git 原生歸檔。歸檔、脫敏並全文搜尋來自 Claude Code、Codex、PiG 等工具的歷史。',
    },
    ja: {
      description:
        'AI コーディングエージェントのセッション履歴をアーカイブし検索するオープンソース CLI と Git ネイティブアーカイブ。Claude Code、Codex、PiG などの履歴を保存し、全文検索できます。',
    },
    ko: {
      description:
        'AI 코딩 에이전트 세션 기록을 아카이브하고 검색하는 오픈 소스 CLI 및 Git 네이티브 아카이브. Claude Code, Codex, PiG 등의 기록을 보관하고 전문 검색할 수 있습니다.',
    },
  },
  'docs-index': {
    zh: {
      title: '文档',
      description: 'atrain 的安装、快速开始、CLI、TUI 与网页浏览器指南、CLI 参考、归档格式、隐私与恢复文档。',
    },
    'zh-Hant': {
      title: '文件',
      description: 'atrain 的安裝、快速開始、CLI、TUI 與網頁瀏覽器指南、CLI 參考、歸檔格式、隱私與恢復文件。',
    },
    ja: {
      title: 'ドキュメント',
      description:
        'atrain のインストール、クイックスタート、CLI、TUI、ウェブビューアガイド、CLI リファレンス、アーカイブフォーマット、プライバシー、復旧のドキュメント。',
    },
    ko: {
      title: '문서',
      description:
        'atrain 설치, 빠른 시작, CLI, TUI, 웹 뷰어 가이드, CLI 레퍼런스, 아카이브 포맷, 개인정보, 복구 문서.',
    },
  },
  installation: {
    zh: { title: '安装', description: '用 npx 试用 atrain、安装发行版二进制文件，或从源码构建。' },
    'zh-Hant': { title: '安裝', description: '用 npx 試用 atrain、安裝發行版二進制文件，或從源碼構建。' },
    ja: { title: 'インストール', description: 'npx で atrain を試す、リリースバイナリをインストールする、またはソースからビルドする。' },
  },
  'quick-start': {
    zh: { title: '快速开始', description: '创建一个临时归档，暂存演示会话，封存，并从 CLI 浏览结果。' },
    'zh-Hant': { title: '快速開始', description: '創建一個臨時歸檔，暫存演示會話，封存，並從 CLI 瀏覽結果。' },
    ja: { title: 'クイックスタート', description: 'スクラッチアーカイブを作成し、デモセッションをステージし、シールして、CLI から閲覧する。' },
  },
  'core-concepts': {
    zh: { title: '核心概念', description: '规范记录、暂存、分片、目录文件、查询投影与单写者同步。' },
    'zh-Hant': { title: '核心概念', description: '規範記錄、暫存、分片、目錄文件、查詢投影與單寫者同步。' },
    ja: { title: 'コアコンセプト', description: '正規レコード、ステージング、シャード、カタログ、クエリ投影、単一ライター同期。' },
  },
  'scanning-real-sessions': {
    zh: { title: '扫描真实会话', description: '配置受支持的来源，增量暂存历史，脱敏秘密信息，并将会话封存进归档。' },
    'zh-Hant': { title: '掃描真實會話', description: '配置受支持的來源，增量暫存歷史，脫敏秘密信息，並將會話封存進歸檔。' },
    ja: { title: '実セッションのスキャン', description: 'サポートされるソースを設定し、履歴を増分的にステージし、シークレットを秘匿し、セッションをアーカイブにシールする。' },
  },
  'browsing-and-filtering': {
    zh: { title: '浏览与筛选', description: '用 SQL 筛选条件列出会话，排序、分页，并查看归档统计。' },
    'zh-Hant': { title: '瀏覽與篩選', description: '用 SQL 篩選條件列出會話，排序、分頁，並查看歸檔統計。' },
    ja: { title: '閲覧とフィルタリング', description: 'SQL フィルターでセッションを列挙し、並べ替え、ページ分割し、アーカイブ統計を検査する。' },
  },
  searching: {
    zh: { title: '搜索', description: '基于 FTS5 的全文搜索，支持筛选、片段和分页。' },
    'zh-Hant': { title: '搜尋', description: '基於 FTS5 的全文搜尋，支持篩選、片段和分頁。' },
    ja: { title: '検索', description: 'FTS5 による全文検索、フィルター、スニペット、ページネーション。' },
  },
  'inspecting-a-session': {
    zh: { title: '检查会话', description: '把会话时间线渲染为文本、JSON 或规范 JSONL。' },
    'zh-Hant': { title: '檢查會話', description: '把會話時間線渲染為文本、JSON 或規範 JSONL。' },
    ja: { title: 'セッションの検査', description: 'セッションのタイムラインをテキスト、JSON、正規 JSONL でレンダリングする。' },
  },
  'tags-notes-and-diffs': {
    zh: { title: '标签、笔记与差异', description: '不改写分片地为会话添加注释，并对两个会话做结构化比较。' },
    'zh-Hant': { title: '標籤、筆記與差異', description: '不改寫分片地為會話添加註釋，並對兩個會話做結構化比較。' },
    ja: { title: 'タグ、ノート、diff', description: 'シャードを書き換えることなくセッションに注釈を付け、2 つのセッションを構造的に比較する。' },
  },
  exporting: {
    zh: { title: '导出', description: '把会话导出为 Markdown、JSON 或规范 JSONL。' },
    'zh-Hant': { title: '匯出', description: '把會話匯出為 Markdown、JSON 或規範 JSONL。' },
    ja: { title: 'エクスポート', description: 'セッションを Markdown、JSON、正規 JSONL としてエクスポートする。' },
  },
  'git-automation': {
    zh: { title: 'Git 自动化', description: '提交、预检、钩子、cron 与 Git LFS。' },
    'zh-Hant': { title: 'Git 自動化', description: '提交、預檢、鉤子、cron 與 Git LFS。' },
    ja: { title: 'Git 自動化', description: 'コミット、プリフライトチェック、フック、cron、Git LFS。' },
  },
  configuration: {
    zh: { title: '配置', description: 'atrain.toml 的每个小节，从归档布局到来源与隐私。' },
    'zh-Hant': { title: '配置', description: 'atrain.toml 的每個小節，從歸檔佈局到來源與隱私。' },
    ja: { title: '設定', description: 'アーカイブレイアウトからソースとプライバシーまで、atrain.toml のすべてのセクション。' },
  },
  'terminal-ui': {
    zh: { title: '终端 UI', description: '在 TUI 中浏览会话、搜索、扫描、封存、保存并运行维护。' },
    'zh-Hant': { title: '終端 UI', description: '在 TUI 中瀏覽會話、搜尋、掃描、封存、保存並運行維護。' },
    ja: { title: 'ターミナル UI', description: 'TUI からセッションの閲覧、検索、スキャン、シール、保存、メンテナンスを実行する。' },
  },
  'web-viewer': {
    zh: { title: '网页浏览器', description: '在浏览器中打开公开的 GitHub 归档，探索各视图、搜索并使用离线缓存。' },
    'zh-Hant': { title: '網頁瀏覽器', description: '在瀏覽器中開啟公開的 GitHub 歸檔，探索各視圖、搜尋並使用離線緩存。' },
    ja: { title: 'Web ビューア', description: '公開済みのアーカイブをブラウザで開き、閲覧し、検索し、分析する — 読み取り専用でオフラインファースト。' },
  },
  'cli-reference': {
    zh: { title: 'CLI 参考', description: '每个命令与参数，含默认值和用法。' },
    'zh-Hant': { title: 'CLI 參考', description: '每個命令與參數，含默認值和用法。' },
    ja: { title: 'CLI リファレンス', description: 'すべてのコマンドとフラグを、デフォルトと使用法とともに。' },
  },
  'json-output-and-exit-codes': {
    zh: { title: 'JSON 输出与退出码', description: '稳定的 JSON 信封、stdout/stderr 约定和退出码。' },
    'zh-Hant': { title: 'JSON 輸出與結束代碼', description: '穩定的 JSON 信封、stdout/stderr 約定和結束代碼。' },
    ja: { title: 'JSON 出力と終了コード', description: '安定した JSON エンベロープ、stdout/stderr の契約、終了コード。' },
  },
  'privacy-and-redaction': {
    zh: { title: '隐私与脱敏', description: '哪些内容会被脱敏，哪些内容绝不会读取，以及归档不保护什么。' },
    'zh-Hant': { title: '隱私與脫敏', description: '哪些內容會被脫敏，哪些內容絕不會讀取，以及歸檔不保護什麼。' },
    ja: { title: 'プライバシーと秘匿', description: '何が秘匿され、何が読まれることなく、アーカイブが保護しないものは何か。' },
  },
  'recovery-and-troubleshooting': {
    zh: { title: '恢复与故障排除', description: '诊断本地状态、查询数据库、分片和 Git/LFS 问题。' },
    'zh-Hant': { title: '恢復與故障排除', description: '診斷本地狀態、查詢數據庫、分片和 Git/LFS 問題。' },
    ja: { title: '復旧とトラブルシューティング', description: 'ローカル状態、クエリデータベース、シャード、Git/LFS の問題を診断する。' },
  },
  development: {
    zh: { title: '开发', description: '构建、测试、lint、预览站点并参与贡献。' },
    'zh-Hant': { title: '開發', description: '構建、測試、lint、預覽站點並參與貢獻。' },
    ja: { title: '開発', description: 'ビルド、テスト、リント、サイトのプレビュー、コントリビュート。' },
  },
  faq: {
    zh: { title: '常见问题', description: '关于来源、存储、隐私、Git 和归档大小的常见问题。' },
    'zh-Hant': { title: '常見問題', description: '關於來源、存儲、隱私、Git 和歸檔大小的常見問題。' },
    ja: { title: 'FAQ', description: 'ソース、ストレージ、プライバシー、Git、アーカイブサイズに関するよくある質問。' },
  },
};

export const PAGES: PageEntry[] = PAGES_BASE.map((page) => ({
  ...page,
  body: { en: page.body.en, ...bodyOverrides[page.key] },
}));

export { SIDEBAR_SECTIONS };
export type { PageEntry };

/** Resolve the body fragment for a page + locale, falling back to English. */
export function resolveBody(page: PageEntry, locale: string): string {
  // The archive format specification is normative and intentionally English-only.
  if (page.key === 'atrain-spec') return page.body.en;
  if (locale !== 'en' && page.body[locale]) {
    return page.body[locale] as string;
  }
  return page.body.en;
}

/** Resolve the docs TOC aside for a page + locale, falling back to English. */
export function resolveToc(page: PageEntry, locale: string): string | undefined {
  if (page.key === 'atrain-spec') return page.toc;
  if (locale === 'en') return page.toc;
  const override = tocOverrides[page.kind as 'doc' | 'docs-index']?.[locale as Locale];
  if (override) return override;
  return page.toc;
}

/** Resolve the localized <title>/description for a page + locale. */
export function resolveMeta(page: PageEntry, locale: string): { title: string; description: string } {
  if (page.key === 'atrain-spec') return { title: page.title, description: page.description };
  const meta = locale === 'en' ? undefined : metaOverrides[page.key]?.[locale as Locale];
  return { title: meta?.title ?? page.title, description: meta?.description ?? page.description };
}

/** True when a page has a real translation for `locale` (not just an English fallback). */
export function hasTranslation(page: PageEntry, locale: string): boolean {
  return locale !== 'en' && Boolean(page.body[locale]);
}