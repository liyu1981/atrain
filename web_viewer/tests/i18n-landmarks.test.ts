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

  it('switching to zh-Hant resolves the zh-Hant landmarks (never zh)', async () => {
    await i18n.changeLanguage('zh-Hant');
    expect(i18n.t('home.title')).toBe('瀏覽 atrain 檔案');
    expect(i18n.t('viewer.tabTimeline')).toBe('時間軸');
    expect(i18n.t('session.pickTitle')).toBe('選擇一個會話');
  });

  it('switching to ja resolves the ja landmarks', async () => {
    await i18n.changeLanguage('ja');
    expect(i18n.t('home.title')).toBe('atrain アーカイブを閲覧');
    expect(i18n.t('viewer.tabTimeline')).toBe('タイムライン');
    expect(i18n.t('session.pickTitle')).toBe('セッションを選択');
  });

  it('switching to ko resolves the ko landmarks', async () => {
    await i18n.changeLanguage('ko');
    expect(i18n.t('home.title')).toBe('atrain 아카이브 탐색');
    expect(i18n.t('viewer.tabTimeline')).toBe('타임라인');
    expect(i18n.t('session.pickTitle')).toBe('세션 선택');
  });

  it('switching to pt resolves the pt landmarks', async () => {
    await i18n.changeLanguage('pt');
    expect(i18n.t('home.title')).toBe('Navegar em um arquivo atrain');
    expect(i18n.t('viewer.tabTimeline')).toBe('Linha do tempo');
    expect(i18n.t('session.pickTitle')).toBe('Escolha uma sessão');
  });

  it('switching to es resolves the es landmarks', async () => {
    await i18n.changeLanguage('es');
    expect(i18n.t('home.title')).toBe('Explorar un archivo atrain');
    expect(i18n.t('viewer.tabTimeline')).toBe('Cronología');
    expect(i18n.t('session.pickTitle')).toBe('Elige una sesión');
  });

  it('switching to fr resolves the fr landmarks', async () => {
    await i18n.changeLanguage('fr');
    expect(i18n.t('home.title')).toBe('Parcourir une archive atrain');
    expect(i18n.t('viewer.tabTimeline')).toBe('Chronologie');
    expect(i18n.t('session.pickTitle')).toBe('Choisissez une session');
  });

  it('switching to de resolves the de landmarks', async () => {
    await i18n.changeLanguage('de');
    expect(i18n.t('home.title')).toBe('Ein atrain-Archiv durchsuchen');
    expect(i18n.t('viewer.tabTimeline')).toBe('Zeitleiste');
    expect(i18n.t('session.pickTitle')).toBe('Wähle eine Session');
  });

  it('switching to ru resolves the ru landmarks', async () => {
    await i18n.changeLanguage('ru');
    expect(i18n.t('home.title')).toBe('Просмотр архива atrain');
    expect(i18n.t('viewer.tabTimeline')).toBe('Хронология');
    expect(i18n.t('session.pickTitle')).toBe('Выберите сессию');
  });

  it('switching to sv resolves the sv landmarks', async () => {
    await i18n.changeLanguage('sv');
    expect(i18n.t('home.title')).toBe('Bläddra i ett atrain-arkiv');
    expect(i18n.t('viewer.tabTimeline')).toBe('Tidslinje');
    expect(i18n.t('session.pickTitle')).toBe('Välj en session');
  });

  it('switching to da resolves the da landmarks', async () => {
    await i18n.changeLanguage('da');
    expect(i18n.t('home.title')).toBe('Bladre i et atrain-arkiv');
    expect(i18n.t('viewer.tabTimeline')).toBe('Tidslinje');
    expect(i18n.t('session.pickTitle')).toBe('Vælg en session');
  });

  it('switching to no resolves the no landmarks', async () => {
    await i18n.changeLanguage('no');
    expect(i18n.t('home.title')).toBe('Bla i et atrain-arkiv');
    expect(i18n.t('viewer.tabTimeline')).toBe('Tidslinje');
    expect(i18n.t('session.pickTitle')).toBe('Velg en økt');
  });

  it('switching to fi resolves the fi landmarks', async () => {
    await i18n.changeLanguage('fi');
    expect(i18n.t('home.title')).toBe('Selaa atrain-arkistoa');
    expect(i18n.t('viewer.tabTimeline')).toBe('Aikajana');
    expect(i18n.t('session.pickTitle')).toBe('Valitse istunto');
  });

  it('switching to is resolves the is landmarks', async () => {
    await i18n.changeLanguage('is');
    expect(i18n.t('home.title')).toBe('Fletta í atrain-safni');
    expect(i18n.t('viewer.tabTimeline')).toBe('Tímálínja');
    expect(i18n.t('session.pickTitle')).toBe('Veldu setningu');
  });

  it('switching back to en restores the en landmarks', async () => {
    await i18n.changeLanguage('en');
    expect(i18n.t('home.title')).toBe('Browse an atrain archive');
    expect(i18n.t('viewer.tabTimeline')).toBe('Timeline');
  });
});