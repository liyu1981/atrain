// Simplified Chinese UI strings. Mirrors en.ts key-for-key (tests/i18n.test.ts
// enforces parity). Product/archival terms follow doc/i18n-plan.md §4.
import type en from './en';

const zh: typeof en = {
  app: {
    title: 'atrain 网页浏览器 — 浏览 agent 轨迹档案',
    description:
      '离线优先、只读的 atrain 档案浏览器，档案发布在 GitHub 上。分片缓存在 OPFS 中并在本地浏览。',
    tagline: '网页浏览器',
    loading: '正在加载 atrain 浏览器…',
  },
  nav: {
    website: '网站',
    github: 'GitHub',
    issues: '问题',
    license: '许可证',
  },
  topbar: {
    hint: '只读 · 离线优先 · 分片缓存在 OPFS',
  },
  footer: {
    copyright: '© 2026 atrain 贡献者 · MIT · 数据保留在你的浏览器中',
  },
  notFound: {
    title: '未找到页面',
    back: '返回仓库选择器',
  },
  mobile: {
    title: '需要桌面浏览器',
    body: '抱歉 —— atrain 网页浏览器不支持移动浏览器。会话表格、键盘搜索和助手标签页是为桌面屏幕构建的；请在桌面或笔记本上打开浏览器。',
    link: 'atrain 网站',
  },
  lang: {
    label: '语言',
  },
};

export default zh;