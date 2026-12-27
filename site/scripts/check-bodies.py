#!/usr/bin/env python3
"""QA check for translated page bodies.

Flags:
  1. Simplified-only Chinese characters in ja/ko files (should never appear in
     Japanese/Korean copy — ja uses traditional-form kanji, ko is hangul).
  2. Non-Chinese CJK (hiragana/katakana) in ko files.
  3. ASCII words embedded directly against CJK characters (stray untranslated
     words like "producesします" or "anything読み取る").
  4. CJK/kana/hangul characters in latin-script locales (pt, es, ...) — always
     stray there.

Usage: python3 scripts/check-bodies.py [locale ...]
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / 'src' / 'content' / 'bodies'

# Simplified-only forms that must not appear in Japanese copy.
SIMPLIFIED_JA = set('们这过还绝对吗为东车马鸟鱼语说读请论证评译试费资赏将仅从余佛作你像云儿凭凯凳删别坏块声壳够头夹夺宁宝对将尔岁屿岭岳帙帮库废开异弃张强当形影彼征径从德忆志忙忧快怀态怂总恼悦悬惊愠惨惯战扎扑执扩抛抢护报担拟拢拥择挂指挤换据掷摄收敌断新方无时显晓暂术机杀权条来板极构某染查标栏树样核格档桥梦检植楼欢歼残殡汇汉汤沟没沥沦沧泄泼泽泾洁济浚涂涌涛涝涞涟涡涨烫烬热焕焉牺犀犁猫献环现珑玛驹驻驼骂骄骆验骤')
# Note: a few above are shared with Japanese (e.g. 将, 来, 板, 极...); the list
# below trims to characters whose Japanese usage differs — we keep the strict
# set small to avoid false alarms and rely on visual review for the rest.
SIMPLIFIED_JA = set('们这过还绝对吗为东车马鸟鱼语说读请论证评译试费资赏应')

HAN = re.compile(r'[\u4e00-\u9fff\u3040-\u30ff]')
ASCII_WORD = re.compile(r'[A-Za-z]{2,}')

# (file, word) pairs that are intentional (e.g. English UI menu paths quoted
# verbatim in translated docs). Keyed by body filename.
ALLOWED = {
    'development.html': {'and'},  # "Settings → Pages → Build and deployment" UI path
}

# English function words that should never appear in ja/ko prose outside code.
EN_STOPWORDS = {
    'the', 'and', 'is', 'are', 'was', 'were', 'has', 'have', 'had', 'will', 'can',
    'could', 'should', 'would', 'not', 'but', 'with', 'from', 'this', 'that',
    'these', 'those', 'into', 'onto', 'over', 'under', 'again', 'there', 'their',
    'which', 'what', 'when', 'where', 'while', 'who', 'whom', 'why', 'how', 'all',
    'each', 'some', 'any', 'more', 'most', 'other', 'such', 'only', 'own', 'same',
    'than', 'too', 'very', 'just', 'also', 'then', 'them', 'they', 'its', 'his',
    'her', 'our', 'your', 'you', 'per', 'via', 'for', 'nor', 'because', 'although',
    'though', 'after', 'before', 'while', 'once', 'always', 'never', 'often',
    'sometimes', 'usually', 'actually', 'really', 'always', 'never', 'see', 'use',
    'uses', 'used', 'using', 'run', 'runs', 'make', 'makes', 'made', 'get', 'gets',
    'give', 'gives', 'keep', 'keeps', 'let', 'lets', 'become', 'becomes', 'need',
    'needs', 'need', 'want', 'wants', 'know', 'knows', 'think', 'thinks', 'look',
    'looks', 'look', 'seem', 'seems', 'help', 'helps', 'show', 'shows', 'try',
    'tries', 'tell', 'tells', 'ask', 'asks', 'work', 'works', 'call', 'calls',
    'consider', 'consider', 'find', 'finds', 'find', 'become', 'leave', 'leaves',
    'feel', 'feels', 'put', 'puts', 'bring', 'brings', 'begin', 'begins', 'keep',
    'hold', 'holds', 'write', 'writes', 'read', 'reads', 'listen', 'listens',
    'follow', 'follows', 'stop', 'stops', 'start', 'starts', 'continue',
    'continue', 'set', 'sets', 'maintain', 'maintains', 'change', 'changes',
    'change', 'remain', 'remains', 'only', 'ever', 'never', 'within', 'without',
    'upon', 'else', 'either', 'neither', 'every', 'another', 'anything',
    'everything', 'something', 'nothing', 'someone', 'everyone', 'nobody',
    'otherwise', 'relies', 'rely', 'relying', 'somewhere', 'anywhere', 'everywhere',
    'something', 'wherever', 'whenever', 'however', 'therefore', 'thus', 'hence',
}


def strip_code(text: str) -> str:
    """Remove <pre> blocks and <code> spans so code samples don't trigger checks."""
    text = re.sub(r'<pre.*?</pre>', ' ', text, flags=re.S)
    text = re.sub(r'<code.*?</code>', ' ', text, flags=re.S)
    # strip tag attributes too (aria-labels etc. keep English in some locales)
    text = re.sub(r'<[^>]+>', ' ', text)
    return text


def check(locale: str) -> int:
    problems = 0
    for path in sorted((ROOT / locale).glob('*.html')):
        text = path.read_text(encoding='utf8')
        # strip code blocks/attributes? keep simple: check whole file.
        # U+FFFD replacement characters anywhere.
        if '\ufffd' in text:
            print(f'{path.name}: contains U+FFFD replacement character')
            problems += 1
        if locale in ('ja',):
            hits = {ch for ch in text if ch in SIMPLIFIED_JA}
            if hits:
                print(f'{path.name}: simplified-only chars: {"".join(sorted(hits))}')
                problems += 1
        # Latin-script locales (pt, es, ...): CJK/kana/hangul are always stray.
        if locale not in ('ja', 'ko', 'zh', 'zh-Hant'):
            cjk = {ch for ch in text
                   if '\u4e00' <= ch <= '\u9fff'
                   or '\u3040' <= ch <= '\u30ff'
                   or '\uac00' <= ch <= '\ud7a3'
                   or '\u1100' <= ch <= '\u11ff'}
            if cjk:
                first = text.find(next(iter(cjk)))
                line = text[: first].count('\n') + 1
                print(f'{path.name}:{line}: CJK chars in {locale}: {"".join(sorted(cjk))}')
                problems += 1
        if locale == 'ko':
            # Korean copy is hangul-only: anything outside hangul/ASCII/common
            # CJK punctuation (CJK ideographs, kana, Vietnamese, ...) is a stray.
            def ko_ok(ch: str) -> bool:
                o = ord(ch)
                return (o < 128
                        or o in (0xB7, 0xA0, 0xAB, 0xBB)  # middle dot, nbsp, « »
                        or 0x2190 <= o <= 0x21FF  # arrows
                        or 0x2500 <= o <= 0x25FF  # box drawing + geometric shapes
                        or 0x2000 <= o <= 0x206F  # general punctuation (— … " ' etc.)
                        or 0x1100 <= o <= 0x11FF   # jamo
                        or 0x3130 <= o <= 0x318F  # compatibility jamo
                        or 0xA960 <= o <= 0xA97F
                        or 0xAC00 <= o <= 0xD7A3  # syllables
                        or 0x3000 <= o <= 0x303F  # CJK punctuation
                        or 0xFF00 <= o <= 0xFFEF)  # fullwidth forms
            stray = {ch for ch in text if not ko_ok(ch)}
            if stray:
                print(f'{path.name}: non-Korean chars: {"".join(sorted(stray))}')
                problems += 1
        if locale == 'ja':
            hangul = {ch for ch in text if '\uac00' <= ch <= '\ud7a3' or '\u1100' <= ch <= '\u11ff'}
            if hangul:
                print(f'{path.name}: hangul in Japanese: {"".join(sorted(hangul))}')
                problems += 1
        # ASCII word glued to CJK (no space on either side where a word would be).
        # ja only: English glued to hangul via particles is grammatical in Korean.
        if locale == 'ja':
            glue = re.compile(r'[\u4e00-\u9fff\u3040-\u30ff]')
            for m in re.finditer(r'(?<![A-Za-z0-9_\-/."\'=])([A-Za-z]{2,})(?![A-Za-z0-9_\-/."\'=])', text):
                word = m.group(1)
                before = text[m.start() - 1] if m.start() else ''
                after = text[m.end()] if m.end() < len(text) else ''
                if glue.match(before or ' ') or glue.match(after or ' '):
                    # allow known-safe tokens adjacent to CJK (brand names, ids, tags)
                    if word.lower() in ('atrain', 'cli', 'tui', 'git', 'lfs', 'json', 'jsonl', 'sqlite', 'fts', 'fts5', 'zstd', 'sha', 'id', 'ids', 'api', 'llm', 'opfs', 'cwd', 'toml', 'md', 'html', 'css', 'js', 'ts', 'uv', 'npm', 'pnpm', 'npx', 'dlx', 'curl', 'bash', 'irm', 'iex', 'cargo', 'rustc', 'rustup', 'cron', 'hook', 'hooks', 'sql', 'http', 'https', 'github', 'pages', 'owner', 'repo', 'ref', 'head', 'main', 'master', 'dev'):
                        continue
                    line = text[: m.start()].count('\n') + 1
                    print(f'{path.name}:{line}: stray English word "{word}" adjacent to CJK')
                    problems += 1
        # English function words in prose (code stripped) — ja/ko only.
        if locale in ('ja', 'ko'):
            prose = strip_code(text)
            allowed = ALLOWED.get(path.name, set())
            for m in re.finditer(r'\b[A-Za-z]{2,}\b', prose):
                if m.group(0).lower() in allowed:
                    continue
                if m.group(0).lower() in EN_STOPWORDS:
                    line = text[: len(text[: m.start()])].count('\n') + 1
                    ctx = prose[max(0, m.start() - 30): m.end() + 30].replace('\n', ' ')
                    print(f'{path.name}: English word "{m.group(0)}" in prose: …{ctx}…')
                    problems += 1
    return problems


def main() -> int:
    locales = sys.argv[1:] or ['ja', 'ko']
    total = 0
    for loc in locales:
        total += check(loc)
    if total:
        print(f'{total} problem(s)')
        return 1
    print('bodies QA OK')
    return 0


if __name__ == '__main__':
    sys.exit(main())