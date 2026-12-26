// Page registry for the marketing site.
//
// `pages.generated.ts` (produced by scripts/extract-bodies.mjs) owns the English
// bodies + page metadata. This file layers optional per-locale body/meta/TOC
// overrides on top: when a page has no translation for the active locale, the
// route falls back to English (see `resolveBody`/`resolveToc`).
//
// To add a translation: drop the fragment at `bodies/<locale>/<key>.html`, add
// the import + entry to `bodyOverrides` (and `metaOverrides` for the localized
// <title>/description). The docs TOC aside is translated once per locale via
// `tocOverrides` (doc pages build their TOC list client-side from headings).
import { PAGES_BASE, SIDEBAR_SECTIONS, type PageEntry } from './pages.generated';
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
import docTocZh from './tos/zh/doc.toc.html?raw';
import docsIndexTocZh from './tos/zh/docs-index.toc.html?raw';

// Per-locale body overrides: page key → locale → fragment. Only translated pages
// appear here; everything else falls back to English at render time.
const bodyOverrides: Record<string, Partial<Record<'zh', string>>> = {
  home: { zh: homeZh },
  'docs-index': { zh: docsIndexZh },
  installation: { zh: installationZh },
  'quick-start': { zh: quickStartZh },
  'core-concepts': { zh: coreConceptsZh },
  'scanning-real-sessions': { zh: scanningRealSessionsZh },
  'browsing-and-filtering': { zh: browsingAndFilteringZh },
  searching: { zh: searchingZh },
  'inspecting-a-session': { zh: inspectingASessionZh },
  'tags-notes-and-diffs': { zh: tagsNotesAndDiffsZh },
  exporting: { zh: exportingZh },
  'git-automation': { zh: gitAutomationZh },
  configuration: { zh: configurationZh },
  'terminal-ui': { zh: terminalUiZh },
  'web-viewer': { zh: webViewZh },
  'cli-reference': { zh: cliReferenceZh },
  'json-output-and-exit-codes': { zh: jsonOutputAndExitCodesZh },
  'privacy-and-redaction': { zh: privacyAndRedactionZh },
  'recovery-and-troubleshooting': { zh: recoveryAndTroubleshootingZh },
  development: { zh: developmentZh },
  faq: { zh: faqZh },
};

// Per-locale <title>/meta-description overrides. The home <title> comes from the
// i18n catalog (meta.homeTitle), so it is not listed here.
const metaOverrides: Record<string, Partial<Record<'zh', { title?: string; description?: string }>>> = {
  home: {
    zh: {
      description:
        '面向 AI 编程 Agent 会话的开源 CLI 与 Git 原生归档。归档、脱敏并全文搜索来自 Claude Code、Codex、PiG 等工具的历史。',
    },
  },
  'docs-index': {
    zh: {
      title: '文档',
      description: 'atrain 的安装、快速开始、CLI、TUI 与网页浏览器指南、CLI 参考、归档格式、隐私与恢复文档。',
    },
  },
  installation: {
    zh: { title: '安装', description: '用 npx 试用 atrain、安装发行版二进制文件，或从源码构建。' },
  },
  'quick-start': {
    zh: { title: '快速开始', description: '创建一个临时归档，暂存演示会话，封存，并从 CLI 浏览结果。' },
  },
  'core-concepts': {
    zh: { title: '核心概念', description: '规范记录、暂存、分片、目录文件、查询投影与单写者同步。' },
  },
  'scanning-real-sessions': {
    zh: { title: '扫描真实会话', description: '配置受支持的来源，增量暂存历史，脱敏秘密信息，并将会话封存进归档。' },
  },
  'browsing-and-filtering': {
    zh: { title: '浏览与筛选', description: '用 SQL 筛选条件列出会话，排序、分页，并查看归档统计。' },
  },
  searching: {
    zh: { title: '搜索', description: '基于 FTS5 的全文搜索，支持筛选、片段和分页。' },
  },
  'inspecting-a-session': {
    zh: { title: '检查会话', description: '把会话时间线渲染为文本、JSON 或规范 JSONL。' },
  },
  'tags-notes-and-diffs': {
    zh: { title: '标签、笔记与差异', description: '不改写分片地为会话添加注释，并对两个会话做结构化比较。' },
  },
  exporting: {
    zh: { title: '导出', description: '把会话导出为 Markdown、JSON 或规范 JSONL。' },
  },
  'git-automation': {
    zh: { title: 'Git 自动化', description: '提交、预检、钩子、cron 与 Git LFS。' },
  },
  configuration: {
    zh: { title: '配置', description: 'atrain.toml 的每个小节，从归档布局到来源与隐私。' },
  },
  'terminal-ui': {
    zh: { title: '终端 UI', description: '在 TUI 中浏览会话、搜索、扫描、封存、保存并运行维护。' },
  },
  'web-viewer': {
    zh: { title: '网页浏览器', description: '在浏览器中打开公开的 GitHub 归档，探索各视图、搜索并使用离线缓存。' },
  },
  'cli-reference': {
    zh: { title: 'CLI 参考', description: '每个命令与参数，含默认值和用法。' },
  },
  'json-output-and-exit-codes': {
    zh: { title: 'JSON 输出与退出码', description: '稳定的 JSON 信封、stdout/stderr 约定和退出码。' },
  },
  'privacy-and-redaction': {
    zh: { title: '隐私与脱敏', description: '哪些内容会被脱敏，哪些内容绝不会读取，以及归档不保护什么。' },
  },
  'recovery-and-troubleshooting': {
    zh: { title: '恢复与故障排除', description: '诊断本地状态、查询数据库、分片和 Git/LFS 问题。' },
  },
  development: {
    zh: { title: '开发', description: '构建、测试、lint、预览站点并参与贡献。' },
  },
  faq: {
    zh: { title: '常见问题', description: '关于来源、存储、隐私、Git 和归档大小的常见问题。' },
  },
};

export const PAGES: PageEntry[] = PAGES_BASE.map((page) => ({
  ...page,
  body: { en: page.body.en, zh: bodyOverrides[page.key]?.zh },
}));

export { SIDEBAR_SECTIONS };
export type { PageEntry };

/** Resolve the body fragment for a page + locale, falling back to English. */
export function resolveBody(page: PageEntry, locale: string): string {
  // The archive format specification is normative and intentionally English-only.
  if (page.key === 'atrain-spec') return page.body.en;
  if (locale !== 'en' && page.body[locale as 'zh']) {
    return page.body[locale as 'zh'] as string;
  }
  return page.body.en;
}

/** Resolve the docs TOC aside for a page + locale, falling back to English. */
export function resolveToc(page: PageEntry, locale: string): string | undefined {
  if (page.key === 'atrain-spec') return page.toc;
  if (locale === 'en') return page.toc;
  if (page.kind === 'docs-index') return docsIndexTocZh;
  if (page.kind === 'doc') return docTocZh;
  return page.toc;
}

/** Resolve the localized <title>/description for a page + locale. */
export function resolveMeta(page: PageEntry, locale: string): { title: string; description: string } {
  if (page.key === 'atrain-spec') return { title: page.title, description: page.description };
  const meta = locale === 'en' ? undefined : metaOverrides[page.key]?.['zh'];
  return { title: meta?.title ?? page.title, description: meta?.description ?? page.description };
}

/** True when a page has a real translation for `locale` (not just an English fallback). */
export function hasTranslation(page: PageEntry, locale: string): boolean {
  return locale !== 'en' && Boolean(page.body[locale as 'zh']);
}