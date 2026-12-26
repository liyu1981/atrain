// B5 landmark smoke test (doc/i18n-plan.md §3.5): switch the viewer's i18n
// instance to zh and assert landmark strings resolve, then back to en. The
// test environment is plain node (no DOM), so this exercises the catalog +
// instance wiring rather than rendered components.
import { describe, expect, it } from 'vitest';
import i18n from '~/i18n';

describe('i18n landmark strings (wave B)', () => {
  it('resolves en landmarks', () => {
    expect(i18n.t('home.title')).toBe('Browse an atrain archive');
    expect(i18n.t('viewer.tabTimeline')).toBe('Timeline');
    expect(i18n.t('session.pickTitle')).toBe('Pick a session');
  });

  it('switching to zh resolves the zh landmarks', async () => {
    await i18n.changeLanguage('zh');
    expect(i18n.t('home.title')).toBe('浏览 atrain 档案');
    expect(i18n.t('viewer.tabTimeline')).toBe('时间线');
    expect(i18n.t('session.pickTitle')).toBe('选择一个会话');
    expect(i18n.t('timeline.noCommitters')).toBe('没有提交者');
    // Plural keys resolve through the _other suffix in zh.
    expect(i18n.t('commits.countCommits', { count: 3 })).toBe('3 个提交');
  });

  it('switching back to en restores the en landmarks', async () => {
    await i18n.changeLanguage('en');
    expect(i18n.t('home.title')).toBe('Browse an atrain archive');
    expect(i18n.t('viewer.tabTimeline')).toBe('Timeline');
  });
});