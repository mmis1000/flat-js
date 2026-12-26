"use strict"
{
    const maybeConfig = {
        title: 'Flat JS VM-in-VM demo',
        theme: {
            accent: 'lime'
        }
    }

    let keyCalls = 0
    const key = () => {
        keyCalls += 1
        return 'missing'
    }

    const skipped = undefined?.[key()]
    const accent = maybeConfig.theme?.accent ?? 'white'

    let score = 2 ** 5
    score %= 13
    score <<= 2

    const state = {
        title: ''
    }

    state.title ||= maybeConfig.title
    state.score ??= score

    const lines = [
        state.title,
        'path=outer Flat VM -> inner self-contained Flat VM -> demo program',
        'accent=' + accent,
        'score=' + state.score,
        'optionalKeyCalls=' + keyCalls,
        'skipped=' + skipped
    ]

    console.log(lines.join(' | '))

    if (typeof document !== 'undefined') {
        const root = document.createElement('main')
        root.id = 'flat-self-contained-vm-demo'
        root.className = 'article'

        const heading = document.createElement('h1')
        heading.textContent = state.title

        const body = document.createElement('pre')
        body.textContent = lines.slice(1).join('\n')
        body.style.color = accent

        root.appendChild(heading)
        root.appendChild(body)
        document.body.appendChild(root)
    }
}