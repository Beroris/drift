// What differs by the system Drift runs on. With nothing here to say otherwise it's Windows.

export const linux = /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent);

/** What the settings Drift can follow belong to, as it's written in a sentence. */
export const system = linux ? 'your desktop' : 'Windows';

if (linux) document.documentElement.dataset.platform = 'linux';
