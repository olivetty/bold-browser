#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Writes src/tree_tables.rt, the tables of the HTML tree builder (src/tree.rt), from the lists of the WHATWG HTML
standard, 13.2.4 to 13.2.6 (https://html.spec.whatwg.org/multipage/parsing.html, read 2026-12-19): the tag names
that tree construction tests, as small numbers; the categories of each (special, scope, formatting, implied end tags);
the SVG names that are not all lowercase; and the DOCTYPEs that set quirks mode.
Usage: python3 -I tools/tree_tables.py"""
import os

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'src', 'tree_tables.rt')

H = ['h1', 'h2', 'h3', 'h4', 'h5', 'h6']
SPECIAL = ('address applet area article aside base basefont bgsound blockquote body br button caption center col '
           'colgroup dd details dir div dl dt embed fieldset figcaption figure footer form frame frameset head '
           'header hgroup hr html iframe img input keygen li link listing main marquee menu meta nav noembed '
           'noframes noscript object ol p param plaintext pre script search section select source style summary '
           'table tbody td template textarea tfoot th thead title tr track ul wbr xmp').split() + H
SCOPE = 'applet caption html table td th marquee object select template'.split()
FORMATTING = 'a b big code em font i nobr s small strike strong tt u'.split()
IMPLIED = 'dd dt li optgroup option p rb rp rt rtc'.split()
THOROUGH = IMPLIED + 'caption colgroup tbody td tfoot th thead tr'.split()
CLOSABLE = THOROUGH[:] + ['body', 'html']
CLOSABLE.remove('caption')
CLOSABLE.remove('colgroup')
BREAKOUT = ('b big blockquote body br center code dd div dl dt em embed head hr i img li listing menu meta nobr ol p '
            'pre ruby s small span strong strike sub sup table tt u ul var').split() + H
OTHER = ('annotation-xml desc dialog foreignobject frameset image malignmark math mglyph mi mn mo ms mtext '
         'optgroup option rb rp rt rtc ruby sarcasm svg').split()
FLAGS = [('SPECIAL', SPECIAL), ('SCOPE', SCOPE), ('FORMATTING', FORMATTING), ('IMPLIED', IMPLIED),
         ('THOROUGH', THOROUGH), ('CLOSABLE', CLOSABLE), ('BREAKOUT', BREAKOUT), ('HEADING', H)]

SVG_TAGS = ('altGlyph altGlyphDef altGlyphItem animateColor animateMotion animateTransform clipPath feBlend '
            'feColorMatrix feComponentTransfer feComposite feConvolveMatrix feDiffuseLighting feDisplacementMap '
            'feDistantLight feDropShadow feFlood feFuncA feFuncB feFuncG feFuncR feGaussianBlur feImage feMerge '
            'feMergeNode feMorphology feOffset fePointLight feSpecularLighting feSpotLight feTile feTurbulence '
            'foreignObject glyphRef linearGradient radialGradient textPath').split()
SVG_ATTRS = ('attributeName attributeType baseFrequency baseProfile calcMode clipPathUnits diffuseConstant edgeMode '
             'filterUnits glyphRef gradientTransform gradientUnits kernelMatrix kernelUnitLength keyPoints keySplines '
             'keyTimes lengthAdjust limitingConeAngle markerHeight markerUnits markerWidth maskContentUnits maskUnits '
             'numOctaves pathLength patternContentUnits patternTransform patternUnits pointsAtX pointsAtY pointsAtZ '
             'preserveAlpha preserveAspectRatio primitiveUnits refX refY repeatCount repeatDur requiredExtensions '
             'requiredFeatures specularConstant specularExponent spreadMethod startOffset stdDeviation stitchTiles '
             'surfaceScale systemLanguage tableValues targetX targetY textLength viewBox viewTarget xChannelSelector '
             'yChannelSelector zoomAndPan').split()

# 13.2.6.4.1, the "initial" insertion mode: the DOCTYPEs that set quirks or limited-quirks mode.
QUIRKS_PUBLIC = ['-//W3O//DTD W3 HTML Strict 3.0//EN//', '-/W3C/DTD HTML 4.0 Transitional/EN', 'HTML']
QUIRKS_SYSTEM = ['http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd']
QUIRKS_PREFIX = [
    '+//Silmaril//dtd html Pro v0r11 19970101//', '-//AS//DTD HTML 3.0 asWedit + extensions//',
    '-//AdvaSoft Ltd//DTD HTML 3.0 asWedit + extensions//', '-//IETF//DTD HTML 2.0 Level 1//',
    '-//IETF//DTD HTML 2.0 Level 2//', '-//IETF//DTD HTML 2.0 Strict Level 1//', '-//IETF//DTD HTML 2.0 Strict Level 2//',
    '-//IETF//DTD HTML 2.0 Strict//', '-//IETF//DTD HTML 2.0//', '-//IETF//DTD HTML 2.1E//', '-//IETF//DTD HTML 3.0//',
    '-//IETF//DTD HTML 3.2 Final//', '-//IETF//DTD HTML 3.2//', '-//IETF//DTD HTML 3//', '-//IETF//DTD HTML Level 0//',
    '-//IETF//DTD HTML Level 1//', '-//IETF//DTD HTML Level 2//', '-//IETF//DTD HTML Level 3//',
    '-//IETF//DTD HTML Strict Level 0//', '-//IETF//DTD HTML Strict Level 1//', '-//IETF//DTD HTML Strict Level 2//',
    '-//IETF//DTD HTML Strict Level 3//', '-//IETF//DTD HTML Strict//', '-//IETF//DTD HTML//',
    '-//Metrius//DTD Metrius Presentational//', '-//Microsoft//DTD Internet Explorer 2.0 HTML Strict//',
    '-//Microsoft//DTD Internet Explorer 2.0 HTML//', '-//Microsoft//DTD Internet Explorer 2.0 Tables//',
    '-//Microsoft//DTD Internet Explorer 3.0 HTML Strict//', '-//Microsoft//DTD Internet Explorer 3.0 HTML//',
    '-//Microsoft//DTD Internet Explorer 3.0 Tables//', '-//Netscape Comm. Corp.//DTD HTML//',
    '-//Netscape Comm. Corp.//DTD Strict HTML//', "-//O'Reilly and Associates//DTD HTML 2.0//",
    "-//O'Reilly and Associates//DTD HTML Extended 1.0//", "-//O'Reilly and Associates//DTD HTML Extended Relaxed 1.0//",
    '-//SQ//DTD HTML 2.0 HoTMetaL + extensions//',
    '-//SoftQuad Software//DTD HoTMetaL PRO 6.0::19990601::extensions to HTML 4.0//',
    '-//SoftQuad//DTD HoTMetaL PRO 4.0::19971010::extensions to HTML 4.0//', '-//Spyglass//DTD HTML 2.0 Extended//',
    '-//Sun Microsystems Corp.//DTD HotJava HTML//', '-//Sun Microsystems Corp.//DTD HotJava Strict HTML//',
    '-//W3C//DTD HTML 3 1995-03-24//', '-//W3C//DTD HTML 3.2 Draft//', '-//W3C//DTD HTML 3.2 Final//',
    '-//W3C//DTD HTML 3.2//', '-//W3C//DTD HTML 3.2S Draft//', '-//W3C//DTD HTML 4.0 Frameset//',
    '-//W3C//DTD HTML 4.0 Transitional//', '-//W3C//DTD HTML Experimental 19960712//',
    '-//W3C//DTD HTML Experimental 970421//', '-//W3C//DTD W3 HTML//', '-//W3O//DTD W3 HTML 3.0//',
    '-//WebTechs//DTD Mozilla HTML 2.0//', '-//WebTechs//DTD Mozilla HTML//']
# Quirks when the system identifier is missing or empty, limited quirks when it is not.
HTML401 = ['-//W3C//DTD HTML 4.01 Frameset//', '-//W3C//DTD HTML 4.01 Transitional//']
LIMITED_PREFIX = ['-//W3C//DTD XHTML 1.0 Frameset//', '-//W3C//DTD XHTML 1.0 Transitional//']


def rows(values, per=24):
    out = []
    for i in range(0, len(values), per):
        out.append('    ' + ', '.join(str(v) for v in values[i:i + per]) + ',')
    return out


def table(name, kind, values, doc):
    return [f'/// {doc}', f'pub static {name}: [{kind}; {len(values)}] = ['] + rows(values) + ['];', '']


def joined(prefix, words, doc):
    """A list of words as one array of bytes and the start of each, with one more start at the end."""
    data, starts = [], [0]
    for w in words:
        data += list(w.encode())
        starts.append(len(data))
    return (table(prefix + '_BYTES', 'u8', data, doc) +
            table(prefix + '_STARTS', 'u16', starts, f'Where each word of {prefix}_BYTES starts, and its end.'))


def main():
    names = sorted(set(SPECIAL + SCOPE + FORMATTING + THOROUGH + CLOSABLE + BREAKOUT + OTHER))
    out = ['// Copyright 2026 olivetty (https://github.com/olivetty)', '// SPDX-License-Identifier: AGPL-3.0-only', '',
           '//! The tables of the HTML tree builder (src/tree.rt). Written by tools/tree_tables.py from the lists of',
           '//! the WHATWG HTML standard, 13.2.4 to 13.2.6: do not edit by hand.', '']
    out.append('/// The tag names that tree construction tests, as numbers: 0 is any other name.')
    for i, n in enumerate(names):
        out.append(f'pub const T_{n.upper().replace("-", "_")}: u32 = {i + 1};')
    out.append(f'pub const TAG_COUNT: usize = {len(names) + 1};')
    out.append('')
    out += joined('TAG', names, 'The tag names in order, lowercase: the name of number i is word i - 1.')
    out.append('/// The categories of an HTML element, as bits of TAG_FLAGS.')
    for bit, (flag, _) in enumerate(FLAGS):
        out.append(f'pub const {flag}: u8 = {1 << bit};')
    out.append('')
    flags = [0] * (len(names) + 1)
    for bit, (_, members) in enumerate(FLAGS):
        for m in members:
            flags[names.index(m) + 1] |= 1 << bit
    out += table('TAG_FLAGS', 'u8', flags, 'The categories of each tag number, for an element in the HTML namespace.')
    by_lower = lambda words: sorted(words, key=str.lower)
    out += joined('SVG_TAG', by_lower(SVG_TAGS), 'SVG tag names that are not all lowercase, in order of their lowercase.')
    out += joined('SVG_ATTR', by_lower(SVG_ATTRS), 'SVG attribute names that are not all lowercase, in order of their '
                  'lowercase.')
    low = lambda words: [w.lower() for w in words]
    out += joined('QUIRKS_PUBLIC', low(QUIRKS_PUBLIC), 'Public identifiers that set quirks mode, lowercase.')
    out += joined('QUIRKS_SYSTEM', low(QUIRKS_SYSTEM), 'The system identifier that sets quirks mode, lowercase.')
    out += joined('QUIRKS_PREFIX', low(QUIRKS_PREFIX), 'Starts of public identifiers that set quirks mode, lowercase.')
    out += joined('HTML401', low(HTML401), 'Starts of public identifiers that set quirks mode with no system '
                  'identifier, limited quirks with one.')
    out += joined('LIMITED_PREFIX', low(LIMITED_PREFIX), 'Starts of public identifiers that set limited quirks mode.')
    open(OUT, 'w').write('\n'.join(out))
    print(f'{OUT}: {len(names)} tag names, {len(SVG_TAGS)} SVG tags, {len(SVG_ATTRS)} SVG attributes, '
          f'{len(QUIRKS_PREFIX)} quirks prefixes')


if __name__ == '__main__':
    main()
