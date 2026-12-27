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
// ko (wave 2) — fully translated: marketing, docs index, and all docs pages.
import homeKo from './bodies/ko/home.html?raw';
import docsIndexKo from './bodies/ko/docs-index.html?raw';
import installationKo from './bodies/ko/installation.html?raw';
import quickStartKo from './bodies/ko/quick-start.html?raw';
import coreConceptsKo from './bodies/ko/core-concepts.html?raw';
import scanningRealSessionsKo from './bodies/ko/scanning-real-sessions.html?raw';
import browsingAndFilteringKo from './bodies/ko/browsing-and-filtering.html?raw';
import searchingKo from './bodies/ko/searching.html?raw';
import inspectingASessionKo from './bodies/ko/inspecting-a-session.html?raw';
import tagsNotesAndDiffsKo from './bodies/ko/tags-notes-and-diffs.html?raw';
import exportingKo from './bodies/ko/exporting.html?raw';
import gitAutomationKo from './bodies/ko/git-automation.html?raw';
import configurationKo from './bodies/ko/configuration.html?raw';
import terminalUiKo from './bodies/ko/terminal-ui.html?raw';
import webViewKo from './bodies/ko/web-viewer.html?raw';
import cliReferenceKo from './bodies/ko/cli-reference.html?raw';
import jsonOutputAndExitCodesKo from './bodies/ko/json-output-and-exit-codes.html?raw';
import privacyAndRedactionKo from './bodies/ko/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingKo from './bodies/ko/recovery-and-troubleshooting.html?raw';
import developmentKo from './bodies/ko/development.html?raw';
import faqKo from './bodies/ko/faq.html?raw';
// pt (wave 3) — fully translated: marketing, docs index, and all docs pages.
import homePt from './bodies/pt/home.html?raw';
import docsIndexPt from './bodies/pt/docs-index.html?raw';
import installationPt from './bodies/pt/installation.html?raw';
import quickStartPt from './bodies/pt/quick-start.html?raw';
import coreConceptsPt from './bodies/pt/core-concepts.html?raw';
import scanningRealSessionsPt from './bodies/pt/scanning-real-sessions.html?raw';
import browsingAndFilteringPt from './bodies/pt/browsing-and-filtering.html?raw';
import searchingPt from './bodies/pt/searching.html?raw';
import inspectingASessionPt from './bodies/pt/inspecting-a-session.html?raw';
import tagsNotesAndDiffsPt from './bodies/pt/tags-notes-and-diffs.html?raw';
import exportingPt from './bodies/pt/exporting.html?raw';
import gitAutomationPt from './bodies/pt/git-automation.html?raw';
import configurationPt from './bodies/pt/configuration.html?raw';
import terminalUiPt from './bodies/pt/terminal-ui.html?raw';
import webViewPt from './bodies/pt/web-viewer.html?raw';
import cliReferencePt from './bodies/pt/cli-reference.html?raw';
import jsonOutputAndExitCodesPt from './bodies/pt/json-output-and-exit-codes.html?raw';
import privacyAndRedactionPt from './bodies/pt/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingPt from './bodies/pt/recovery-and-troubleshooting.html?raw';
import developmentPt from './bodies/pt/development.html?raw';
import faqPt from './bodies/pt/faq.html?raw';
// es (wave 3) — fully translated: marketing, docs index, and all docs pages.
import homeEs from './bodies/es/home.html?raw';
import docsIndexEs from './bodies/es/docs-index.html?raw';
import installationEs from './bodies/es/installation.html?raw';
import quickStartEs from './bodies/es/quick-start.html?raw';
import coreConceptsEs from './bodies/es/core-concepts.html?raw';
import scanningRealSessionsEs from './bodies/es/scanning-real-sessions.html?raw';
import browsingAndFilteringEs from './bodies/es/browsing-and-filtering.html?raw';
import searchingEs from './bodies/es/searching.html?raw';
import inspectingASessionEs from './bodies/es/inspecting-a-session.html?raw';
import tagsNotesAndDiffsEs from './bodies/es/tags-notes-and-diffs.html?raw';
import exportingEs from './bodies/es/exporting.html?raw';
import gitAutomationEs from './bodies/es/git-automation.html?raw';
import configurationEs from './bodies/es/configuration.html?raw';
import terminalUiEs from './bodies/es/terminal-ui.html?raw';
import webViewEs from './bodies/es/web-viewer.html?raw';
import cliReferenceEs from './bodies/es/cli-reference.html?raw';
import jsonOutputAndExitCodesEs from './bodies/es/json-output-and-exit-codes.html?raw';
import privacyAndRedactionEs from './bodies/es/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingEs from './bodies/es/recovery-and-troubleshooting.html?raw';
import developmentEs from './bodies/es/development.html?raw';
import faqEs from './bodies/es/faq.html?raw';
// fr (wave 4) — fully translated: marketing, docs index, and all docs pages.
import homeFr from './bodies/fr/home.html?raw';
import docsIndexFr from './bodies/fr/docs-index.html?raw';
import installationFr from './bodies/fr/installation.html?raw';
import quickStartFr from './bodies/fr/quick-start.html?raw';
import coreConceptsFr from './bodies/fr/core-concepts.html?raw';
import scanningRealSessionsFr from './bodies/fr/scanning-real-sessions.html?raw';
import browsingAndFilteringFr from './bodies/fr/browsing-and-filtering.html?raw';
import searchingFr from './bodies/fr/searching.html?raw';
import inspectingASessionFr from './bodies/fr/inspecting-a-session.html?raw';
import tagsNotesAndDiffsFr from './bodies/fr/tags-notes-and-diffs.html?raw';
import exportingFr from './bodies/fr/exporting.html?raw';
import gitAutomationFr from './bodies/fr/git-automation.html?raw';
import configurationFr from './bodies/fr/configuration.html?raw';
import terminalUiFr from './bodies/fr/terminal-ui.html?raw';
import webViewFr from './bodies/fr/web-viewer.html?raw';
import cliReferenceFr from './bodies/fr/cli-reference.html?raw';
import jsonOutputAndExitCodesFr from './bodies/fr/json-output-and-exit-codes.html?raw';
import privacyAndRedactionFr from './bodies/fr/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingFr from './bodies/fr/recovery-and-troubleshooting.html?raw';
import developmentFr from './bodies/fr/development.html?raw';
import faqFr from './bodies/fr/faq.html?raw';
// de (wave 4) — fully translated: marketing, docs index, and all docs pages.
import homeDe from './bodies/de/home.html?raw';
import docsIndexDe from './bodies/de/docs-index.html?raw';
import installationDe from './bodies/de/installation.html?raw';
import quickStartDe from './bodies/de/quick-start.html?raw';
import coreConceptsDe from './bodies/de/core-concepts.html?raw';
import scanningRealSessionsDe from './bodies/de/scanning-real-sessions.html?raw';
import browsingAndFilteringDe from './bodies/de/browsing-and-filtering.html?raw';
import searchingDe from './bodies/de/searching.html?raw';
import inspectingASessionDe from './bodies/de/inspecting-a-session.html?raw';
import tagsNotesAndDiffsDe from './bodies/de/tags-notes-and-diffs.html?raw';
import exportingDe from './bodies/de/exporting.html?raw';
import gitAutomationDe from './bodies/de/git-automation.html?raw';
import configurationDe from './bodies/de/configuration.html?raw';
import terminalUiDe from './bodies/de/terminal-ui.html?raw';
import webViewDe from './bodies/de/web-viewer.html?raw';
import cliReferenceDe from './bodies/de/cli-reference.html?raw';
import jsonOutputAndExitCodesDe from './bodies/de/json-output-and-exit-codes.html?raw';
import privacyAndRedactionDe from './bodies/de/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingDe from './bodies/de/recovery-and-troubleshooting.html?raw';
import developmentDe from './bodies/de/development.html?raw';
import faqDe from './bodies/de/faq.html?raw';
// ru (wave 4) — fully translated: marketing, docs index, and all docs pages.
import homeRu from './bodies/ru/home.html?raw';
import docsIndexRu from './bodies/ru/docs-index.html?raw';
import installationRu from './bodies/ru/installation.html?raw';
import quickStartRu from './bodies/ru/quick-start.html?raw';
import coreConceptsRu from './bodies/ru/core-concepts.html?raw';
import scanningRealSessionsRu from './bodies/ru/scanning-real-sessions.html?raw';
import browsingAndFilteringRu from './bodies/ru/browsing-and-filtering.html?raw';
import searchingRu from './bodies/ru/searching.html?raw';
import inspectingASessionRu from './bodies/ru/inspecting-a-session.html?raw';
import tagsNotesAndDiffsRu from './bodies/ru/tags-notes-and-diffs.html?raw';
import exportingRu from './bodies/ru/exporting.html?raw';
import gitAutomationRu from './bodies/ru/git-automation.html?raw';
import configurationRu from './bodies/ru/configuration.html?raw';
import terminalUiRu from './bodies/ru/terminal-ui.html?raw';
import webViewRu from './bodies/ru/web-viewer.html?raw';
import cliReferenceRu from './bodies/ru/cli-reference.html?raw';
import jsonOutputAndExitCodesRu from './bodies/ru/json-output-and-exit-codes.html?raw';
import privacyAndRedactionRu from './bodies/ru/privacy-and-redaction.html?raw';
import recoveryAndTroubleshootingRu from './bodies/ru/recovery-and-troubleshooting.html?raw';
import developmentRu from './bodies/ru/development.html?raw';
import faqRu from './bodies/ru/faq.html?raw';
import docTocZh from './tos/zh/doc.toc.html?raw';
import docsIndexTocZh from './tos/zh/docs-index.toc.html?raw';
import docTocZhHant from './tos/zh-Hant/doc.toc.html?raw';
import docsIndexTocZhHant from './tos/zh-Hant/docs-index.toc.html?raw';
import docTocJa from './tos/ja/doc.toc.html?raw';
import docsIndexTocJa from './tos/ja/docs-index.toc.html?raw';
import docTocKo from './tos/ko/doc.toc.html?raw';
import docsIndexTocKo from './tos/ko/docs-index.toc.html?raw';
import docTocPt from './tos/pt/doc.toc.html?raw';
import docsIndexTocPt from './tos/pt/docs-index.toc.html?raw';
import docTocEs from './tos/es/doc.toc.html?raw';
import docsIndexTocEs from './tos/es/docs-index.toc.html?raw';
import docTocFr from './tos/fr/doc.toc.html?raw';
import docsIndexTocFr from './tos/fr/docs-index.toc.html?raw';
import docTocDe from './tos/de/doc.toc.html?raw';
import docsIndexTocDe from './tos/de/docs-index.toc.html?raw';
import docTocRu from './tos/ru/doc.toc.html?raw';
import docsIndexTocRu from './tos/ru/docs-index.toc.html?raw';

// Per-locale body overrides: page key → locale → fragment. Only translated pages
// appear here; everything else falls back to English at render time.
const bodyOverrides: Record<string, Partial<Record<Locale, string>>> = {
  home: { zh: homeZh, 'zh-Hant': homeZhHant, ja: homeJa, ko: homeKo, pt: homePt, es: homeEs, fr: homeFr, de: homeDe, ru: homeRu },
  'docs-index': { zh: docsIndexZh, 'zh-Hant': docsIndexZhHant, ja: docsIndexJa, ko: docsIndexKo, pt: docsIndexPt, es: docsIndexEs, fr: docsIndexFr, de: docsIndexDe, ru: docsIndexRu },
  installation: { zh: installationZh, 'zh-Hant': installationZhHant, ja: installationJa, ko: installationKo, pt: installationPt, es: installationEs, fr: installationFr, de: installationDe, ru: installationRu },
  'quick-start': { zh: quickStartZh, 'zh-Hant': quickStartZhHant, ja: quickStartJa, ko: quickStartKo, pt: quickStartPt, es: quickStartEs, fr: quickStartFr, de: quickStartDe, ru: quickStartRu },
  'core-concepts': { zh: coreConceptsZh, 'zh-Hant': coreConceptsZhHant, ja: coreConceptsJa, ko: coreConceptsKo, pt: coreConceptsPt, es: coreConceptsEs, fr: coreConceptsFr, de: coreConceptsDe, ru: coreConceptsRu },
  'scanning-real-sessions': { zh: scanningRealSessionsZh, 'zh-Hant': scanningRealSessionsZhHant, ja: scanningRealSessionsJa, ko: scanningRealSessionsKo, pt: scanningRealSessionsPt, es: scanningRealSessionsEs, fr: scanningRealSessionsFr, de: scanningRealSessionsDe, ru: scanningRealSessionsRu },
  'browsing-and-filtering': { zh: browsingAndFilteringZh, 'zh-Hant': browsingAndFilteringZhHant, ja: browsingAndFilteringJa, ko: browsingAndFilteringKo, pt: browsingAndFilteringPt, es: browsingAndFilteringEs, fr: browsingAndFilteringFr, de: browsingAndFilteringDe, ru: browsingAndFilteringRu },
  searching: { zh: searchingZh, 'zh-Hant': searchingZhHant, ja: searchingJa, ko: searchingKo, pt: searchingPt, es: searchingEs, fr: searchingFr, de: searchingDe, ru: searchingRu },
  'inspecting-a-session': { zh: inspectingASessionZh, 'zh-Hant': inspectingASessionZhHant, ja: inspectingASessionJa, ko: inspectingASessionKo, pt: inspectingASessionPt, es: inspectingASessionEs, fr: inspectingASessionFr, de: inspectingASessionDe, ru: inspectingASessionRu },
  'tags-notes-and-diffs': { zh: tagsNotesAndDiffsZh, 'zh-Hant': tagsNotesAndDiffsZhHant, ja: tagsNotesAndDiffsJa, ko: tagsNotesAndDiffsKo, pt: tagsNotesAndDiffsPt, es: tagsNotesAndDiffsEs, fr: tagsNotesAndDiffsFr, de: tagsNotesAndDiffsDe, ru: tagsNotesAndDiffsRu },
  exporting: { zh: exportingZh, 'zh-Hant': exportingZhHant, ja: exportingJa, ko: exportingKo, pt: exportingPt, es: exportingEs, fr: exportingFr, de: exportingDe, ru: exportingRu },
  'git-automation': { zh: gitAutomationZh, 'zh-Hant': gitAutomationZhHant, ja: gitAutomationJa, ko: gitAutomationKo, pt: gitAutomationPt, es: gitAutomationEs, fr: gitAutomationFr, de: gitAutomationDe, ru: gitAutomationRu },
  configuration: { zh: configurationZh, 'zh-Hant': configurationZhHant, ja: configurationJa, ko: configurationKo, pt: configurationPt, es: configurationEs, fr: configurationFr, de: configurationDe, ru: configurationRu },
  'terminal-ui': { zh: terminalUiZh, 'zh-Hant': terminalUiZhHant, ja: terminalUiJa, ko: terminalUiKo, pt: terminalUiPt, es: terminalUiEs, fr: terminalUiFr, de: terminalUiDe, ru: terminalUiRu },
  'web-viewer': { zh: webViewZh, 'zh-Hant': webViewZhHant, ja: webViewJa, ko: webViewKo, pt: webViewPt, es: webViewEs, fr: webViewFr, de: webViewDe, ru: webViewRu },
  'cli-reference': { zh: cliReferenceZh, 'zh-Hant': cliReferenceZhHant, ja: cliReferenceJa, ko: cliReferenceKo, pt: cliReferencePt, es: cliReferenceEs, fr: cliReferenceFr, de: cliReferenceDe, ru: cliReferenceRu },
  'json-output-and-exit-codes': { zh: jsonOutputAndExitCodesZh, 'zh-Hant': jsonOutputAndExitCodesZhHant, ja: jsonOutputAndExitCodesJa, ko: jsonOutputAndExitCodesKo, pt: jsonOutputAndExitCodesPt, es: jsonOutputAndExitCodesEs, fr: jsonOutputAndExitCodesFr, de: jsonOutputAndExitCodesDe, ru: jsonOutputAndExitCodesRu },
  'privacy-and-redaction': { zh: privacyAndRedactionZh, 'zh-Hant': privacyAndRedactionZhHant, ja: privacyAndRedactionJa, ko: privacyAndRedactionKo, pt: privacyAndRedactionPt, es: privacyAndRedactionEs, fr: privacyAndRedactionFr, de: privacyAndRedactionDe, ru: privacyAndRedactionRu },
  'recovery-and-troubleshooting': { zh: recoveryAndTroubleshootingZh, 'zh-Hant': recoveryAndTroubleshootingZhHant, ja: recoveryAndTroubleshootingJa, ko: recoveryAndTroubleshootingKo, pt: recoveryAndTroubleshootingPt, es: recoveryAndTroubleshootingEs, fr: recoveryAndTroubleshootingFr, de: recoveryAndTroubleshootingDe, ru: recoveryAndTroubleshootingRu },
  development: { zh: developmentZh, 'zh-Hant': developmentZhHant, ja: developmentJa, ko: developmentKo, pt: developmentPt, es: developmentEs, fr: developmentFr, de: developmentDe, ru: developmentRu },
  faq: { zh: faqZh, 'zh-Hant': faqZhHant, ja: faqJa, ko: faqKo, pt: faqPt, es: faqEs, fr: faqFr, de: faqDe, ru: faqRu },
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
    pt: docsIndexTocPt,
    es: docsIndexTocEs,
    fr: docsIndexTocFr,
    de: docsIndexTocDe,
    ru: docsIndexTocRu,
  },
  doc: { zh: docTocZh, 'zh-Hant': docTocZhHant, ja: docTocJa, ko: docTocKo, pt: docTocPt, es: docTocEs, fr: docTocFr, de: docTocDe, ru: docTocRu },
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
    pt: {
      description:
        'CLI open source e arquivo nativo do Git para sessões de agentes de codificação de IA. Arquive, oculte e busque com texto completo históricos do Claude Code, Codex, PiG e mais.',
    },
    es: {
      description:
        'CLI de código abierto y archivo nativo de Git para sesiones de agentes de codificación de IA. Archiva, oculta y busca con texto completo historiales de Claude Code, Codex, PiG y más.',
    },
    fr: {
      description:
        'CLI open source et archive native Git pour les sessions d\'agents de codage IA. Archivez, occultez et recherchez en texte intégral les historiques de Claude Code, Codex, PiG et plus.',
    },
    de: {
      description:
        'Open-Source-CLI und Git-native Archive für Sessions von KI-Coding-Agenten. Archiviere, schwärze und durchsuche Verläufe von Claude Code, Codex, PiG und mehr per Volltextsuche.',
    },
    ru: {
      description:
        'Открытый CLI и нативный для Git архив для сессий агентов ИИ-кодинга. Архивируйте, скрывайте и ищите по полному тексту истории из Claude Code, Codex, PiG и других инструментов.',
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
    pt: {
      title: 'Documentação',
      description:
        'Instalação, início rápido, guias de CLI, TUI e Visualizador web, referência da CLI, formato do arquivo, privacidade e recuperação do atrain.',
    },
    es: {
      title: 'Documentación',
      description:
        'Instalación, inicio rápido, guías de CLI, TUI y visor web, referencia de la CLI, formato del archivo, privacidad y recuperación de atrain.',
    },
    fr: {
      title: 'Documentation',
      description: 'Installation, démarrage rapide, guides CLI, TUI et Visionneuse web, référence CLI, format d\'archive, confidentialité et récupération d\'atrain.',
    },
    de: {
      title: 'Dokumentation',
      description: 'Installation, Schnellstart, CLI-, TUI- und Web-Viewer-Anleitungen, CLI-Referenz, Archivformat, Privatsphäre und Wiederherstellung für atrain.',
    },
    ru: {
      title: 'Документация',
      description: 'Установка, быстрый старт, руководства по CLI, TUI и веб-просмотрщику, справочник CLI, формат архива, приватность и восстановление для atrain.',
    },
  },
  installation: {
    zh: { title: '安装', description: '用 npx 试用 atrain、安装发行版二进制文件，或从源码构建。' },
    'zh-Hant': { title: '安裝', description: '用 npx 試用 atrain、安裝發行版二進制文件，或從源碼構建。' },
    ja: { title: 'インストール', description: 'npx で atrain を試す、リリースバイナリをインストールする、またはソースからビルドする。' },
    ko: { title: '설치', description: 'npx로 atrain을 사용해 보고, 릴리스 바이너리를 설치하거나 소스에서 빌드합니다.' },
    pt: { title: 'Instalação', description: 'Experimente o atrain com npx, instale um binário de release ou compile a partir do código-fonte.' },
    es: { title: 'Instalación', description: 'Prueba atrain con npx, instala un binario de release o compílalo desde el código fuente.' },
    fr: { title: 'Installation', description: 'Essayez atrain avec npx, installez un binaire de release ou compilez à partir des sources.' },
    de: { title: 'Installation', description: 'Probiere atrain mit npx aus, installiere eine Release-Binärdatei oder baue aus dem Quellcode.' },
    ru: { title: 'Установка', description: 'Попробуйте atrain через npx, установите релизный бинарный файл или соберите из исходного кода.' },
  },
  'quick-start': {
    zh: { title: '快速开始', description: '创建一个临时归档，暂存演示会话，封存，并从 CLI 浏览结果。' },
    'zh-Hant': { title: '快速開始', description: '創建一個臨時歸檔，暫存演示會話，封存，並從 CLI 瀏覽結果。' },
    ja: { title: 'クイックスタート', description: 'スクラッチアーカイブを作成し、デモセッションをステージし、シールして、CLI から閲覧する。' },
    ko: { title: '빠른 시작', description: '스크래치 아카이브를 만들고, 데모 세션을 스테이징하고, 봉인한 뒤 CLI에서 살펴봅니다.' },
    pt: { title: 'Início rápido', description: 'Crie um arquivo de rascunho, faça o stage de sessões de demonstração, sele e navegue pela CLI.' },
    es: { title: 'Inicio rápido', description: 'Crea un archivo de prueba, prepara sesiones de demostración, sella y explora desde la CLI.' },
    fr: { title: 'Démarrage rapide', description: 'Créez une archive d\'essai, mettez en stage des sessions de démonstration, scellez-les et naviguez dans le résultat via la CLI.' },
    de: { title: 'Schnellstart', description: 'Erstelle ein Scratch-Archiv, stage Demo-Sessions, siegle sie und durchblättere das Ergebnis über die CLI.' },
    ru: { title: 'Быстрый старт', description: 'Создайте черновой архив, поставьте в staging демонстрационные сессии, запечатайте их и просмотрите результат через CLI.' },
  },
  'core-concepts': {
    zh: { title: '核心概念', description: '规范记录、暂存、分片、目录文件、查询投影与单写者同步。' },
    'zh-Hant': { title: '核心概念', description: '規範記錄、暫存、分片、目錄文件、查詢投影與單寫者同步。' },
    ja: { title: 'コアコンセプト', description: '正規レコード、ステージング、シャード、カタログ、クエリ投影、単一ライター同期。' },
    ko: { title: '핵심 개념', description: '정규 레코드, 스테이징, 샤드, 카탈로그, 쿼리 프로젝션, 단일 작성자 동기화.' },
    pt: { title: 'Conceitos principais', description: 'Registros canônicos, staging, shards, catálogos, projeção de consulta e sincronização com escritor único.' },
    es: { title: 'Conceptos principales', description: 'Registros canónicos, staging, shards, catálogos, proyección de consulta y sincronización con escritor único.' },
    fr: { title: 'Concepts fondamentaux', description: 'Registres canoniques, staging, shards, catalogues, projection de requête et synchronisation à écrivain unique.' },
    de: { title: 'Kernkonzepte', description: 'Kanonische Records, Staging, Shard, Kataloge, Query-Projektion und Single-Writer-Sync.' },
    ru: { title: 'Основные понятия', description: 'Канонические записи, staging, шарды, каталоги, проекция запросов и синхронизация с одним писателем.' },
  },
  'scanning-real-sessions': {
    zh: { title: '扫描真实会话', description: '配置受支持的来源，增量暂存历史，脱敏秘密信息，并将会话封存进归档。' },
    'zh-Hant': { title: '掃描真實會話', description: '配置受支持的來源，增量暫存歷史，脫敏秘密信息，並將會話封存進歸檔。' },
    ja: { title: '実セッションのスキャン', description: 'サポートされるソースを設定し、履歴を増分的にステージし、シークレットを秘匿し、セッションをアーカイブにシールする。' },
    ko: { title: '실제 세션 스캔', description: '지원되는 소스를 설정하고, 기록을 증분으로 스테이징하고, 비밀을 마스킹하고, 세션을 아카이브에 봉인합니다.' },
    pt: { title: 'Escaneando sessões reais', description: 'Configure origens suportadas, faça o stage de históricos incrementalmente, oculte segredos e sele sessões no seu arquivo.' },
    es: { title: 'Escanear sesiones reales', description: 'Configura orígenes compatibles, prepara historiales incrementalmente, oculta secretos y sella sesiones en tu archivo.' },
    fr: { title: 'Scanner des sessions réelles', description: 'Configurez des sources prises en charge, mettez les historiques en stage par incréments, occultez les secrets et scellez les sessions dans votre archive.' },
    de: { title: 'Echte Sessions scannen', description: 'Konfiguriere unterstützte Quellen, stage Verläufe inkrementell, schwärze Geheimnisse und siegle Sessions ins Archiv.' },
    ru: { title: 'Сканирование реальных сессий', description: 'Настраивайте поддерживаемые источники, добавляйте истории в staging по мере поступления, скрывайте секреты и запечатывайте сессии в архив.' },
  },
  'browsing-and-filtering': {
    zh: { title: '浏览与筛选', description: '用 SQL 筛选条件列出会话，排序、分页，并查看归档统计。' },
    'zh-Hant': { title: '瀏覽與篩選', description: '用 SQL 篩選條件列出會話，排序、分頁，並查看歸檔統計。' },
    ja: { title: '閲覧とフィルタリング', description: 'SQL フィルターでセッションを列挙し、並べ替え、ページ分割し、アーカイブ統計を検査する。' },
    ko: { title: '탐색 및 필터링', description: 'SQL 필터로 세션을 나열하고, 정렬하고, 페이지네이션하고, 아카이브 통계를 점검합니다.' },
    pt: { title: 'Navegação e filtros', description: 'Liste sessões com filtros SQL, ordene, pagine e inspecione as estatísticas do arquivo.' },
    es: { title: 'Exploración y filtros', description: 'Lista sesiones con filtros SQL, ordena, pagina e inspecciona las estadísticas del archivo.' },
    fr: { title: 'Navigation et filtrage', description: 'Listez les sessions avec des filtres SQL, triez, paginatez et inspectez les statistiques de l\'archive.' },
    de: { title: 'Browse und Filtern', description: 'Liste Sessions mit SQL-Filtern auf, sortiere, blättere durch und prüfe die Archivstatistiken.' },
    ru: { title: 'Просмотр и фильтрация', description: 'Перечисляйте сессии с SQL-фильтрами, сортируйте, выполняйте постраничный просмотр и проверяйте статистику архива.' },
  },
  searching: {
    zh: { title: '搜索', description: '基于 FTS5 的全文搜索，支持筛选、片段和分页。' },
    'zh-Hant': { title: '搜尋', description: '基於 FTS5 的全文搜尋，支持篩選、片段和分頁。' },
    ja: { title: '検索', description: 'FTS5 による全文検索、フィルター、スニペット、ページネーション。' },
    ko: { title: '검색', description: 'FTS5 전문 검색, 필터, 스니펫, 페이지네이션.' },
    pt: { title: 'Busca', description: 'Busca de texto completo com FTS5, filtros, trechos e paginação.' },
    es: { title: 'Búsqueda', description: 'Búsqueda de texto completo con FTS5, filtros, fragmentos y paginación.' },
    fr: { title: 'Recherche', description: 'Recherche en texte intégral avec FTS5, filtres, extraits et pagination.' },
    de: { title: 'Suche', description: 'Volltextsuche mit FTS5, Filtern, Snippets und Paginierung.' },
    ru: { title: 'Поиск', description: 'Полнотекстовый поиск с FTS5, фильтрами, сниппетами и постраничной навигацией.' },
  },
  'inspecting-a-session': {
    zh: { title: '检查会话', description: '把会话时间线渲染为文本、JSON 或规范 JSONL。' },
    'zh-Hant': { title: '檢查會話', description: '把會話時間線渲染為文本、JSON 或規範 JSONL。' },
    ja: { title: 'セッションの検査', description: 'セッションのタイムラインをテキスト、JSON、正規 JSONL でレンダリングする。' },
    ko: { title: '세션 검사', description: '세션 타임라인을 텍스트, JSON, 정규 JSONL로 렌더링합니다.' },
    pt: { title: 'Inspecionando uma sessão', description: 'Renderize timelines de sessão como texto, JSON ou JSONL canônico.' },
    es: { title: 'Inspeccionar una sesión', description: 'Renderiza líneas de tiempo de sesiones como texto, JSON o JSONL canónico.' },
    fr: { title: 'Inspecter une session', description: 'Affichez les timelines de session sous forme de texte, JSON ou JSONL canonique.' },
    de: { title: 'Eine Session ansehen', description: 'Rendert Session-Timelines als Text, JSON oder kanonisches JSONL.' },
    ru: { title: 'Просмотр сессии', description: 'Отображайте таймлайны сессий как текст, JSON или канонический JSONL.' },
  },
  'tags-notes-and-diffs': {
    zh: { title: '标签、笔记与差异', description: '不改写分片地为会话添加注释，并对两个会话做结构化比较。' },
    'zh-Hant': { title: '標籤、筆記與差異', description: '不改寫分片地為會話添加註釋，並對兩個會話做結構化比較。' },
    ja: { title: 'タグ、ノート、diff', description: 'シャードを書き換えることなくセッションに注釈を付け、2 つのセッションを構造的に比較する。' },
    ko: { title: '태그, 노트, 차이', description: '샤드를 다시 쓰지 않고 세션에 주석을 달고, 두 세션을 구조적으로 비교합니다.' },
    pt: { title: 'Tags, notas e diffs', description: 'Anote sessões sem reescrever shards e compare duas sessões estruturalmente.' },
    es: { title: 'Etiquetas, notas y diffs', description: 'Anota sesiones sin reescribir shards y compara dos sesiones estructuralmente.' },
    fr: { title: 'Étiquettes, notes et diffs', description: 'Annotez des sessions sans réécrire les shards et comparez deux sessions structurellement.' },
    de: { title: 'Tags, Notizen und Diffs', description: 'Versehe Sessions ohne Umschreiben von Shard mit Annotationen und vergliche zwei Sessions strukturell.' },
    ru: { title: 'Теги, заметки и диффы', description: 'Добавляйте аннотации к сессиям без перезаписи шардов и структурированно сравнивайте две сессии.' },
  },
  exporting: {
    zh: { title: '导出', description: '把会话导出为 Markdown、JSON 或规范 JSONL。' },
    'zh-Hant': { title: '匯出', description: '把會話匯出為 Markdown、JSON 或規範 JSONL。' },
    ja: { title: 'エクスポート', description: 'セッションを Markdown、JSON、正規 JSONL としてエクスポートする。' },
    ko: { title: '내보내기', description: '세션을 Markdown, JSON, 정규 JSONL로 내보냅니다.' },
    pt: { title: 'Exportação', description: 'Exporte sessões como Markdown, JSON ou JSONL canônico.' },
    es: { title: 'Exportación', description: 'Exporta sesiones como Markdown, JSON o JSONL canónico.' },
    fr: { title: 'Export', description: 'Exportez des sessions en Markdown, JSON ou JSONL canonique.' },
    de: { title: 'Export', description: 'Exportiere Sessions als Markdown, JSON oder kanonisches JSONL.' },
    ru: { title: 'Экспорт', description: 'Экспортируйте сессии как Markdown, JSON или канонический JSONL.' },
  },
  'git-automation': {
    zh: { title: 'Git 自动化', description: '提交、预检、钩子、cron 与 Git LFS。' },
    'zh-Hant': { title: 'Git 自動化', description: '提交、預檢、鉤子、cron 與 Git LFS。' },
    ja: { title: 'Git 自動化', description: 'コミット、プリフライトチェック、フック、cron、Git LFS。' },
    ko: { title: 'Git 자동화', description: '커밋, 사전 점검, 훅, cron, Git LFS.' },
    pt: { title: 'Automação com Git', description: 'Commits, verificações de pré-voo, hooks, cron e Git LFS.' },
    es: { title: 'Automatización con Git', description: 'Commits, verificaciones previas, hooks, cron y Git LFS.' },
    fr: { title: 'Automatisation Git', description: 'Commits, vérifications préalables, hooks, cron et Git LFS.' },
    de: { title: 'Git-Automatisierung', description: 'Commits, Pre-Flight-Checks, Hooks, Cron und Git LFS.' },
    ru: { title: 'Автоматизация Git', description: 'Коммиты, предварительные проверки, хуки, cron и Git LFS.' },
  },
  configuration: {
    zh: { title: '配置', description: 'atrain.toml 的每个小节，从归档布局到来源与隐私。' },
    'zh-Hant': { title: '配置', description: 'atrain.toml 的每個小節，從歸檔佈局到來源與隱私。' },
    ja: { title: '設定', description: 'アーカイブレイアウトからソースとプライバシーまで、atrain.toml のすべてのセクション。' },
    ko: { title: '설정', description: '아카이브 레이아웃부터 소스와 개인정보까지, atrain.toml의 모든 섹션.' },
    pt: { title: 'Configuração', description: 'Cada seção do atrain.toml, do layout do arquivo às origens e à privacidade.' },
    es: { title: 'Configuración', description: 'Cada sección de atrain.toml, desde el layout del archivo hasta los orígenes y la privacidad.' },
    fr: { title: 'Configuration', description: 'Chaque section de atrain.toml, de la structure de l\'archive aux sources et à la confidentialité.' },
    de: { title: 'Konfiguration', description: 'Jeder Abschnitt von atrain.toml, vom Archiv-Layout bis zu Quellen und Privatsphäre.' },
    ru: { title: 'Конфигурация', description: 'Каждый раздел atrain.toml — от раскладки архива до источников и приватности.' },
  },
  'terminal-ui': {
    zh: { title: '终端 UI', description: '在 TUI 中浏览会话、搜索、扫描、封存、保存并运行维护。' },
    'zh-Hant': { title: '終端 UI', description: '在 TUI 中瀏覽會話、搜尋、掃描、封存、保存並運行維護。' },
    ja: { title: 'ターミナル UI', description: 'TUI からセッションの閲覧、検索、スキャン、シール、保存、メンテナンスを実行する。' },
    ko: { title: '터미널 UI', description: 'TUI에서 세션을 살펴보고, 검색하고, 스캔하고, 봉인하고, 저장하고, 유지 보수를 실행합니다.' },
    pt: { title: 'UI de terminal', description: 'Navegue por sessões, busque, escaneie, sele, salve e execute manutenção pela TUI.' },
    es: { title: 'UI de terminal', description: 'Explora sesiones, busca, escanea, sella, guarda y ejecuta mantenimiento desde la TUI.' },
    fr: { title: 'Interface terminal', description: 'Naviguez, recherchez, analysez, scellez, sauvegardez et lancez la maintenance depuis la TUI.' },
    de: { title: 'Terminal-UI', description: 'Durchblättere, suche, scanne, siegle, speichere und führe Wartung über die TUI aus.' },
    ru: { title: 'Терминальный интерфейс', description: 'Просматривайте сессии, ищите, сканируйте, запечатывайте, сохраняйте и запускайте обслуживание из TUI.' },
  },
  'web-viewer': {
    zh: { title: '网页浏览器', description: '在浏览器中打开公开的 GitHub 归档，探索各视图、搜索并使用离线缓存。' },
    'zh-Hant': { title: '網頁瀏覽器', description: '在瀏覽器中開啟公開的 GitHub 歸檔，探索各視圖、搜尋並使用離線緩存。' },
    ja: { title: 'Web ビューア', description: '公開済みのアーカイブをブラウザで開き、閲覧し、検索し、分析する — 読み取り専用でオフラインファースト。' },
    ko: { title: '웹 뷰어', description: '게시된 아카이브를 브라우저에서 열고, 탐색하고, 검색하고, 분석합니다 — 읽기 전용, 오프라인 우선.' },
    pt: { title: 'Visualizador web', description: 'Abra arquivos públicos do GitHub no navegador, explore as visões, pesquise e use o cache offline.' },
    es: { title: 'Visor web', description: 'Abre archivos públicos de GitHub en el navegador, explora las vistas, busca y usa la caché sin conexión.' },
    fr: { title: 'Visionneuse web', description: 'Ouvrez des archives GitHub publiques dans le navigateur, explorez les vues, recherchez et utilisez le cache hors ligne.' },
    de: { title: 'Web-Viewer', description: 'Öffentliche GitHub-Archive im Browser öffnen, Ansichten erkunden, suchen und den Offline-Cache nutzen.' },
    ru: { title: 'Веб-просмотрщик', description: 'Открывайте публичные архивы GitHub в браузере, изучайте представления, ищите и используйте офлайн-кэш.' },
  },
  'cli-reference': {
    zh: { title: 'CLI 参考', description: '每个命令与参数，含默认值和用法。' },
    'zh-Hant': { title: 'CLI 參考', description: '每個命令與參數，含默認值和用法。' },
    ja: { title: 'CLI リファレンス', description: 'すべてのコマンドとフラグを、デフォルトと使用法とともに。' },
    ko: { title: 'CLI 레퍼런스', description: '모든 명령과 플래그, 기본값과 사용법.' },
    pt: { title: 'Referência da CLI', description: 'Cada comando e flag, com padrões e uso.' },
    es: { title: 'Referencia de la CLI', description: 'Cada comando y flag, con valores predeterminados y uso.' },
    fr: { title: 'Référence CLI', description: 'Chaque commande et drapeau, avec valeurs par défaut et usage.' },
    de: { title: 'CLI-Referenz', description: 'Jeden Command und Flag, mit Standardwerten und Verwendung.' },
    ru: { title: 'Справочник CLI', description: 'Каждая команда и флаг, со значениями по умолчанию и примерами использования.' },
  },
  'json-output-and-exit-codes': {
    zh: { title: 'JSON 输出与退出码', description: '稳定的 JSON 信封、stdout/stderr 约定和退出码。' },
    'zh-Hant': { title: 'JSON 輸出與結束代碼', description: '穩定的 JSON 信封、stdout/stderr 約定和結束代碼。' },
    ja: { title: 'JSON 出力と終了コード', description: '安定した JSON エンベロープ、stdout/stderr の契約、終了コード。' },
    ko: { title: 'JSON 출력 및 종료 코드', description: '안정된 JSON 봉투, stdout/stderr 계약, 종료 코드.' },
    pt: { title: 'Saída JSON e códigos de saída', description: 'O envelope JSON estável, o contrato de stdout/stderr e os códigos de saída.' },
    es: { title: 'Salida JSON y códigos de salida', description: 'El envelope JSON estable, el contrato de stdout/stderr y los códigos de salida.' },
    fr: { title: 'Sortie JSON et codes de sortie', description: 'L\'enveloppe JSON stable, le contrat stdout/stderr et les codes de sortie.' },
    de: { title: 'JSON-Ausgabe und Exit-Codes', description: 'Das stabile JSON-Envelope, das stdout/stderr-Vertragsmodell und die Exit-Codes.' },
    ru: { title: 'JSON-вывод и коды завершения', description: 'Стабильный JSON-конверт, контракты stdout/stderr и коды завершения.' },
  },
  'privacy-and-redaction': {
    zh: { title: '隐私与脱敏', description: '哪些内容会被脱敏，哪些内容绝不会读取，以及归档不保护什么。' },
    'zh-Hant': { title: '隱私與脫敏', description: '哪些內容會被脫敏，哪些內容絕不會讀取，以及歸檔不保護什麼。' },
    ja: { title: 'プライバシーと秘匿', description: '何が秘匿され、何が読まれることなく、アーカイブが保護しないものは何か。' },
    ko: { title: '개인정보 및 비공개 처리', description: '무엇이 비공개 처리되는지, 무엇이 결코 읽히지 않는지, 그리고 아카이브가 보호하지 못하는 것.' },
    pt: { title: 'Privacidade e ocultação', description: 'O que é ocultado, o que nunca é lido e o que o arquivo não protege.' },
    es: { title: 'Privacidad y ocultación', description: 'Qué se oculta, qué nunca se lee y qué no protege el archivo.' },
    fr: { title: 'Confidentialité et occultation', description: 'Ce qui est occulté, ce qui n\'est jamais lu et ce que l\'archive ne protège pas.' },
    de: { title: 'Privatsphäre und Schwärzung', description: 'Was geschwärzt wird, was nie gelesen wird und was das Archiv nicht schützt.' },
    ru: { title: 'Приватность и скрытие', description: 'Что скрывается, что никогда не читается и что архив не защищает.' },
  },
  'recovery-and-troubleshooting': {
    zh: { title: '恢复与故障排除', description: '诊断本地状态、查询数据库、分片和 Git/LFS 问题。' },
    'zh-Hant': { title: '恢復與故障排除', description: '診斷本地狀態、查詢數據庫、分片和 Git/LFS 問題。' },
    ja: { title: '復旧とトラブルシューティング', description: 'ローカル状態、クエリデータベース、シャード、Git/LFS の問題を診断する。' },
    ko: { title: '복구 및 문제 해결', description: '로컬 상태, 쿼리 데이터베이스, 샤드, Git/LFS 문제를 진단합니다.' },
    pt: { title: 'Recuperação e solução de problemas', description: 'Diagnostique problemas de estado local, banco de dados de consulta, shard e Git/LFS.' },
    es: { title: 'Recuperación y solución de problemas', description: 'Diagnostica problemas de estado local, base de datos de consulta, shards y Git/LFS.' },
    fr: { title: 'Récupération et dépannage', description: 'Diagnostiquez les problèmes d\'état local, de base de données de requête, de shard et Git/LFS.' },
    de: { title: 'Wiederherstellung und Fehlerbehebung', description: 'Diagnostiziere lokale Zustände, Query-Datenbanken, Shard- und Git/LFS-Probleme.' },
    ru: { title: 'Восстановление и устранение неполадок', description: 'Диагностика проблем локального состояния, базы данных запросов, шардов и Git/LFS.' },
  },
  development: {
    zh: { title: '开发', description: '构建、测试、lint、预览站点并参与贡献。' },
    'zh-Hant': { title: '開發', description: '構建、測試、lint、預覽站點並參與貢獻。' },
    ja: { title: '開発', description: 'ビルド、テスト、リント、サイトのプレビュー、コントリビュート。' },
    ko: { title: '개발', description: '빌드, 테스트, 린트, 사이트 미리보기, 기여하기.' },
    pt: { title: 'Desenvolvimento', description: 'Build, teste, lint, pré-visualize o site e contribua.' },
    es: { title: 'Desarrollo', description: 'Build, prueba, lint, previsualiza el sitio y contribuye.' },
    fr: { title: 'Développement', description: 'Build, test, lint, prévisualisez le site et contribuez.' },
    de: { title: 'Entwicklung', description: 'Build, Test, Lint, Site-Vorschau und Mitwirken.' },
    ru: { title: 'Разработка', description: 'Сборка, тесты, линт, предпросмотр сайта и вклад в развитие.' },
  },
  faq: {
    zh: { title: '常见问题', description: '关于来源、存储、隐私、Git 和归档大小的常见问题。' },
    'zh-Hant': { title: '常見問題', description: '關於來源、存儲、隱私、Git 和歸檔大小的常見問題。' },
    ja: { title: 'FAQ', description: 'ソース、ストレージ、プライバシー、Git、アーカイブサイズに関するよくある質問。' },
    ko: { title: 'FAQ', description: '소스, 저장, 개인정보, Git, 아카이브 크기에 대한 흔한 질문.' },
    pt: { title: 'FAQ', description: 'Perguntas frequentes sobre origens, armazenamento, privacidade, Git e tamanho do arquivo.' },
    es: { title: 'FAQ', description: 'Preguntas frecuentes sobre orígenes, almacenamiento, privacidad, Git y tamaño del archivo.' },
    fr: { title: 'FAQ', description: 'Questions fréquentes sur les sources, le stockage, la confidentialité, Git et la taille des archives.' },
    de: { title: 'FAQ', description: 'Häufige Fragen zu Quellen, Speicherung, Privatsphäre, Git und Archivgröße.' },
    ru: { title: 'FAQ', description: 'Часто задаваемые вопросы об источниках, хранении, приватности, Git и размере архива.' },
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