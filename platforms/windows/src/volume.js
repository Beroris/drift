// How loud a tab plays. The engine can mute a page but not turn it down, and every tab shares one
// volume in Windows, so this runs in the page, in each of its documents from their start.
//
// Sound leaves a page in two ways, and each is turned down once:
// - Web Audio: what the page connects to an audio context's destination goes through a gain of the
//   tab's own first. That has to be there before the page connects anything, since what is already
//   connected can't be found again, so it's there at full volume too.
// - Audio and video elements: what the page sets as the volume is multiplied by the tab's level on
//   its way in, and the page reads back what it set. That part waits until the tab is turned down.
//   An element the page has put through Web Audio is left to the gain.
//
// The page mustn't learn how Drift speaks to this. So nothing here is looked up on what a page can
// change after its start: the engine's own functions are kept from now.
(() => {
  'use strict';
  const WORD = '__SWITCH__';
  let level = __LEVEL__;
  const call = Reflect.apply;
  const { defineProperty, defineProperties, getOwnPropertyDescriptor, getOwnPropertyDescriptors, getPrototypeOf } = Object;
  const { dispatchEvent } = EventTarget.prototype;
  const Custom = CustomEvent;
  const reader = (type, name) => type && getOwnPropertyDescriptor(type.prototype, name)?.get;
  /** A collection that carries its own methods. */
  const own = (thing) => defineProperties(thing, getOwnPropertyDescriptors(getPrototypeOf(thing)));

  /** Things that may go away, each held once. */
  const Ref = WeakRef;
  const { deref } = Ref.prototype;
  const crowd = () => {
    const known = own(new WeakSet());
    const refs = own(new Set());
    const each = (act) => refs.forEach((ref) => {
      const thing = call(deref, ref, []);
      if (thing) act(thing);
      else refs.delete(ref);
    });
    const add = (thing) => {
      if (known.has(thing)) return;
      known.add(thing);
      refs.add(new Ref(thing));
      if (refs.size % 256 === 0) each(() => {});
    };
    return { add, each };
  };

  /** Puts `act` before one of the engine's functions, which looks and answers as it did. */
  const before = (type, name, act) => {
    const real = getOwnPropertyDescriptor(type.prototype, name);
    if (typeof real?.value !== 'function') return;
    real.value = new Proxy(real.value, {
      __proto__: null,
      apply(native, self, args) {
        const first = args[0];
        try { act(self, args); } catch {}
        const answer = call(native, self, args);
        // `connect` answers with what it was given, which is to be the page's own.
        return answer !== undefined && answer === args[0] ? first : answer;
      },
    });
    defineProperty(type.prototype, name, real);
  };

  // ---------- Audio and video elements ----------

  const Media = HTMLMediaElement;
  const volume = getOwnPropertyDescriptor(Media.prototype, 'volume');
  /** The elements seen so far, what the page asked of each, and those that play through Web Audio. */
  const elements = crowd();
  const asked = own(new WeakMap());
  const routed = own(new WeakSet());
  let taming = false;

  const put = (element) => call(volume.set, element, [asked.get(element) * (routed.has(element) ? 1 : level)]);

  /** Takes an element on: what it plays at now is what the page asked for. */
  const adopt = (element) => {
    elements.add(element);
    if (!taming || asked.has(element)) return;
    asked.set(element, call(volume.get, element, []));
    put(element);
  };

  const everyElement = () => {
    for (const element of document.querySelectorAll('audio, video')) adopt(element);
    elements.each((element) => {
      adopt(element);
      put(element);
    });
  };

  /** From the first time the tab is turned down. */
  const tame = () => {
    if (taming) return;
    taming = true;
    defineProperty(Media.prototype, 'volume', {
      configurable: true,
      enumerable: volume.enumerable,
      get() {
        // On anything but an audio or video element this throws, as it always did.
        const now = call(volume.get, this, []);
        return asked.has(this) ? asked.get(this) : now;
      },
      set(value) {
        const wanted = Number(value);
        // What the engine would refuse, it refuses itself.
        if (!(wanted >= 0 && wanted <= 1) || !(this instanceof Media)) return call(volume.set, this, [value]);
        elements.add(this);
        asked.set(this, wanted);
        put(this);
      },
    });
    const meet = (event) => {
      if (event.target instanceof Media) adopt(event.target);
    };
    for (const name of ['loadstart', 'play', 'playing']) addEventListener(name, meet, true);
    if (document.readyState === 'loading') addEventListener('DOMContentLoaded', everyElement, { once: true });
  };

  // An element made in script and never put in the page is only met when it's played.
  before(Media, 'play', (element) => {
    if (element instanceof Media) adopt(element);
  });

  // ---------- Web Audio ----------

  const contexts = crowd();
  /** Each context's own gain, or null for one that renders to memory and not to the speakers. */
  const gains = own(new WeakMap());
  const { AudioNode: Node, AudioParam: Param, BaseAudioContext: Base, GainNode: Gain, MediaElementAudioSourceNode: Source } = window;
  const contextOf = reader(Node, 'context');
  const destinationOf = reader(Base, 'destination');
  const timeOf = reader(Base, 'currentTime');
  const stateOf = reader(Base, 'state');
  const lengthOf = reader(window.OfflineAudioContext, 'length');
  const elementOf = reader(Source, 'mediaElement');
  const paramOf = reader(Gain, 'gain');
  const connect = Node?.prototype.connect;
  const { cancelScheduledValues, setValueAtTime, linearRampToValueAtTime } = Param?.prototype ?? {};
  const value = Param && getOwnPropertyDescriptor(Param.prototype, 'value');
  /** How the destination mixes what comes in, which the gain has to do in its place. */
  const channels = Node && getOwnPropertyDescriptor(Node.prototype, 'channelCount');
  const mixing = Node && getOwnPropertyDescriptor(Node.prototype, 'channelInterpretation');

  const offline = (context) => {
    try {
      call(lengthOf, context, []);
      return true;
    } catch {
      return false;
    }
  };

  /** The gain that stands before `target`, if that is where a context's sound leaves the page. */
  const gate = (target, make) => {
    // Throws for what isn't a node, such as a parameter: that is connected as it always was.
    const context = call(contextOf, target, []);
    if (call(destinationOf, context, []) !== target) return null;
    let gain = gains.get(context);
    if (gain === undefined && make) {
      gain = offline(context) ? null : new Gain(context, { __proto__: null, gain: level, channelCountMode: 'explicit' });
      gains.set(context, gain);
      if (gain) {
        call(connect, gain, [target]);
        contexts.add(context);
        call(dispatchEvent, window, [new Custom(WORD + '.on')]);
      }
    }
    if (gain && make) {
      call(channels.set, gain, [call(channels.get, target, [])]);
      call(mixing.set, gain, [call(mixing.get, target, [])]);
    }
    return gain;
  };

  if (Node) {
    before(Node, 'connect', (node, args) => {
      if (node instanceof Source) {
        const element = call(elementOf, node, []);
        routed.add(element);
        if (asked.has(element)) put(element);
      }
      const gain = gate(args[0], true);
      if (gain) args[0] = gain;
    });
    before(Node, 'disconnect', (_, args) => {
      const gain = args.length && gate(args[0], false);
      if (gain) args[0] = gain;
    });
  }

  const turn = (context) => {
    const param = call(paramOf, gains.get(context), []);
    const now = call(timeOf, context, []);
    call(cancelScheduledValues, param, [now]);
    // Paused, it has to be there already when the sound comes back.
    if (call(stateOf, context, []) !== 'running') return call(value.set, param, [level]);
    // Over a moment, for a jump is heard as a click.
    call(setValueAtTime, param, [call(value.get, param, []), now]);
    call(linearRampToValueAtTime, param, [level, now + 0.02]);
  };

  // ---------- What Drift says ----------

  const hear = (said) => {
    const next = +said;
    if (!(next >= 0 && next <= 1) || next === level) return;
    level = next;
    contexts.each(turn);
    tame();
    everyElement();
  };

  const { preventDefault, stopImmediatePropagation } = Event.prototype;
  const { startsWith, slice } = String.prototype;
  const reasonOf = reader(window.PromiseRejectionEvent, 'reason');
  const detailOf = reader(Custom, 'detail');

  // Where Drift has a script world of its own, and to frames, it says the level with an event. Its
  // name is made afresh each run, so a page can't say it.
  addEventListener(WORD, (event) => {
    call(stopImmediatePropagation, event, []);
    hear(call(detailOf, event, []));
  }, true);

  // Where it speaks from the page's own world, any function it called could be the page's.
  // It throws instead, in a promise that nobody catches: this hears of it before the page does.
  addEventListener('unhandledrejection', (event) => {
    const reason = call(reasonOf, event, []);
    if (typeof reason !== 'string' || !call(startsWith, reason, [WORD])) return;
    call(preventDefault, event, []);
    call(stopImmediatePropagation, event, []);
    hear(call(slice, reason, [WORD.length]));
  }, true);

  if (level < 1) {
    tame();
    if (document.readyState !== 'loading') everyElement();
  }
})();
