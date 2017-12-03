(function (global) {
  'use strict';

  var VOID_ELEMENTS = ['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr'];
  var RAW_TEXT_ELEMENTS = ['script', 'style'];
  var nodesById = {};
  var nextId = 1;
  var dirty = false;
  var focusedElement = null;
  var TEXT_INPUT_TYPES = ['', 'text', 'search', 'email', 'url', 'password', 'tel', 'number'];
  var boxes = {};
  var viewport = { width: 1024, height: 640, pageHeight: 0, scrollY: 0 };
  var timers = [];
  var nextTimerId = 1;
  var MAX_TIMERS_PER_TICK = 100;

  function markDirty() {
    dirty = true;
  }

  function addTimer(callback, delay, args, repeats) {
    var timer = {
      id: nextTimerId++,
      callback: typeof callback === 'function' ? callback : new Function(String(callback)),
      args: args,
      interval: Math.max(Number(delay) || 0, repeats ? 10 : 0),
      repeats: repeats
    };
    timer.due = Date.now() + timer.interval;
    timers.push(timer);
    return timer.id;
  }

  function clearTimer(id) {
    timers = timers.filter(function (timer) { return timer.id !== id; });
  }

  function runDueTimers() {
    var now = Date.now();
    var due = timers.filter(function (timer) { return timer.due <= now; }).slice(0, MAX_TIMERS_PER_TICK);
    due.forEach(function (timer) {
      if (timer.repeats) {
        timer.due = now + timer.interval;
      } else {
        clearTimer(timer.id);
      }
      try {
        timer.callback.apply(global, timer.args);
      } catch (error) {
        __snagLog('timer error:', error && error.stack || error);
      }
    });
  }

  function extend(base, members) {
    var prototype = Object.create(base);
    Object.getOwnPropertyNames(members).forEach(function (name) {
      Object.defineProperty(prototype, name, Object.getOwnPropertyDescriptor(members, name));
    });
    return prototype;
  }

  function register(node) {
    node._id = nextId++;
    nodesById[node._id] = node;
    node.childNodes = [];
    node.parentNode = null;
    return node;
  }

  function isClassicScript(element) {
    var type = (element.getAttribute('type') || '').trim().toLowerCase();
    return ['', 'text/javascript', 'application/javascript', 'text/ecmascript'].indexOf(type) >= 0;
  }

  function queueScripts(node) {
    if (!document.contains(node)) {
      return;
    }
    var candidates = node.nodeType === 1 && node.localName === 'script' ? [node] : [];
    collect(node, function (element) { return element.localName === 'script'; }).forEach(function (script) {
      candidates.push(script);
    });
    candidates.forEach(function (script) {
      if (script._started || !isClassicScript(script)) {
        return;
      }
      script._started = true;
      __snagQueueScript(String(script._id), script.getAttribute('src') || '', script.textContent);
    });
  }

  function detach(node) {
    var parent = node.parentNode;
    if (!parent) {
      return;
    }
    parent.childNodes.splice(parent.childNodes.indexOf(node), 1);
    node.parentNode = null;
    markDirty();
  }

  function sibling(node, step) {
    if (!node.parentNode) {
      return null;
    }
    var siblings = node.parentNode.childNodes;
    return siblings[siblings.indexOf(node) + step] || null;
  }

  function elementSibling(node, step) {
    var next = sibling(node, step);
    while (next && next.nodeType !== 1) {
      next = sibling(next, step);
    }
    return next;
  }

  function escapeText(text) {
    return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  }

  function escapeAttribute(text) {
    return text.replace(/&/g, '&amp;').replace(/"/g, '&quot;');
  }

  function serialize(node, includeIds) {
    if (node.nodeType === 3) {
      var parentTag = node.parentNode && node.parentNode.localName;
      return RAW_TEXT_ELEMENTS.indexOf(parentTag) >= 0 ? node.data : escapeText(node.data);
    }
    if (node.nodeType !== 1) {
      return serializeChildren(node, includeIds);
    }
    var markup = '<' + node.localName;
    var attributes = node._attributes;
    if (node._style) {
      attributes.style = node._style.cssText;
    }
    Object.keys(attributes).forEach(function (name) {
      markup += ' ' + name + '="' + escapeAttribute(attributes[name]) + '"';
    });
    if (includeIds) {
      markup += ' data-snag-id="' + node._id + '"';
      if (node === focusedElement) {
        markup += ' data-snag-focused=""';
      }
    }
    markup += '>';
    if (VOID_ELEMENTS.indexOf(node.localName) >= 0) {
      return markup;
    }
    return markup + serializeChildren(node, includeIds) + '</' + node.localName + '>';
  }

  function serializeChildren(node, includeIds) {
    return node.childNodes.map(function (child) {
      return serialize(child, includeIds);
    }).join('');
  }

  function adopt(tree) {
    if (typeof tree === 'string') {
      return document.createTextNode(tree);
    }
    var element = document.createElement(tree.t);
    Object.keys(tree.a).forEach(function (name) {
      element._attributes[name] = tree.a[name];
    });
    tree.c.forEach(function (child) {
      element.appendChild(adopt(child));
    });
    return element;
  }

  function toNodes(items) {
    return Array.prototype.map.call(items, function (item) {
      return typeof item === 'object' ? item : document.createTextNode(String(item));
    });
  }

  function parseFragment(markup) {
    return JSON.parse(__snagParseHtml(String(markup))).c.map(adopt);
  }

  function collect(root, predicate) {
    var found = [];
    (function walk(node) {
      node.childNodes.forEach(function (child) {
        if (child.nodeType === 1) {
          if (predicate(child)) {
            found.push(child);
          }
          walk(child);
        }
      });
    })(root);
    return found;
  }

  function splitTopLevel(text, separator) {
    var parts = [];
    var depth = 0;
    var current = '';
    for (var index = 0; index < text.length; index++) {
      var character = text.charAt(index);
      depth += character === '(' || character === '[' ? 1 : character === ')' || character === ']' ? -1 : 0;
      if (character === separator && depth === 0) {
        parts.push(current);
        current = '';
      } else {
        current += character;
      }
    }
    parts.push(current);
    return parts;
  }

  function parseSelector(selector) {
    return splitTopLevel(selector, ',').map(function (part) {
      var steps = [];
      var combinator = ' ';
      var spaced = part.trim().replace(/\s*([>+~])\s*(?![^\[(]*[\])])/g, ' $1 ');
      splitTopLevel(spaced, ' ').forEach(function (token) {
        if (!token) {
          return;
        }
        if (token === '>' || token === '+' || token === '~') {
          combinator = token;
          return;
        }
        steps.push({ combinator: combinator, compound: parseCompound(token) });
        combinator = ' ';
      });
      return steps;
    });
  }

  function parseCompound(token) {
    var compound = { tag: null, ids: [], classes: [], attributes: [], pseudos: [] };
    var pattern = /([#.]?)([\w-]+|\*)|\[([\w-]+)(?:([~|^$*]?=)["']?([^"'\]]*)["']?)?\]|:([\w-]+)(?:\(([^)]*)\))?/g;
    var match;
    while ((match = pattern.exec(token))) {
      if (match[6]) {
        compound.pseudos.push({ name: match[6].toLowerCase(), argument: match[7] });
      } else if (match[3]) {
        compound.attributes.push({ name: match[3], operator: match[4], value: match[5] });
      } else if (match[1] === '#') {
        compound.ids.push(match[2]);
      } else if (match[1] === '.') {
        compound.classes.push(match[2]);
      } else if (match[2] !== '*') {
        compound.tag = match[2].toLowerCase();
      }
    }
    return compound;
  }

  var ATTRIBUTE_OPERATORS = {
    '=': function (actual, expected) { return actual === expected; },
    '~=': function (actual, expected) { return actual.split(/\s+/).indexOf(expected) >= 0; },
    '|=': function (actual, expected) { return actual === expected || actual.indexOf(expected + '-') === 0; },
    '^=': function (actual, expected) { return expected !== '' && actual.indexOf(expected) === 0; },
    '$=': function (actual, expected) { return expected !== '' && actual.slice(-expected.length) === expected; },
    '*=': function (actual, expected) { return expected !== '' && actual.indexOf(expected) >= 0; }
  };

  function elementSiblings(element) {
    return element.parentNode ? element.parentNode.childNodes.filter(function (node) { return node.nodeType === 1; }) : [element];
  }

  function matchesNth(position, formula) {
    var text = String(formula).replace(/\s+/g, '').toLowerCase();
    if (text === 'odd') {
      return position % 2 === 1;
    }
    if (text === 'even') {
      return position % 2 === 0;
    }
    var parts = /^([+-]?\d*)n([+-]\d+)?$/.exec(text);
    if (!parts) {
      return position === Number(text);
    }
    var step = parts[1] === '' || parts[1] === '+' ? 1 : parts[1] === '-' ? -1 : Number(parts[1]);
    var offset = Number(parts[2] || 0);
    return step === 0 ? position === offset : (position - offset) / step >= 0 && (position - offset) % step === 0;
  }

  var PSEUDO_CLASSES = {
    'first-child': function (element) { return elementSiblings(element)[0] === element; },
    'last-child': function (element) {
      var siblings = elementSiblings(element);
      return siblings[siblings.length - 1] === element;
    },
    'only-child': function (element) { return elementSiblings(element).length === 1; },
    'nth-child': function (element, argument) {
      return matchesNth(elementSiblings(element).indexOf(element) + 1, argument);
    },
    'not': function (element, argument) { return !matchesSelector(element, argument); },
    'checked': function (element) { return element.hasAttribute('checked') || element.hasAttribute('selected'); },
    'disabled': function (element) { return element.hasAttribute('disabled'); },
    'enabled': function (element) { return !element.hasAttribute('disabled'); },
    'empty': function (element) { return element.childNodes.length === 0; },
    'root': function (element) { return element === document.documentElement; },
    'focus': function (element) { return element === focusedElement; },
    'link': function (element) { return element.localName === 'a' && element.hasAttribute('href'); },
    'visited': function () { return false; },
    'hover': function () { return false; },
    'active': function () { return false; }
  };

  function matchesCompound(element, compound) {
    if (compound.tag && element.localName !== compound.tag) {
      return false;
    }
    var classes = element.className.split(/\s+/);
    return compound.ids.every(function (id) { return element.id === id; }) &&
      compound.classes.every(function (name) { return classes.indexOf(name) >= 0; }) &&
      compound.attributes.every(function (attribute) {
        var value = element.getAttribute(attribute.name);
        return value !== null && (!attribute.operator || ATTRIBUTE_OPERATORS[attribute.operator](value, attribute.value));
      }) &&
      compound.pseudos.every(function (pseudo) {
        var test = PSEUDO_CLASSES[pseudo.name];
        return test ? test(element, pseudo.argument) : false;
      });
  }

  function matchesSteps(element, steps, index) {
    if (!element || element.nodeType !== 1 || !matchesCompound(element, steps[index].compound)) {
      return false;
    }
    if (index === 0) {
      return true;
    }
    var combinator = steps[index].combinator;
    if (combinator === '>') {
      return matchesSteps(element.parentNode, steps, index - 1);
    }
    if (combinator === '+') {
      return matchesSteps(element.previousElementSibling, steps, index - 1);
    }
    if (combinator === '~') {
      for (var before = element.previousElementSibling; before; before = before.previousElementSibling) {
        if (matchesSteps(before, steps, index - 1)) {
          return true;
        }
      }
      return false;
    }
    for (var ancestor = element.parentNode; ancestor; ancestor = ancestor.parentNode) {
      if (matchesSteps(ancestor, steps, index - 1)) {
        return true;
      }
    }
    return false;
  }

  function matchesSelector(element, selector) {
    return parseSelector(selector).some(function (steps) {
      return matchesSteps(element, steps, steps.length - 1);
    });
  }

  function toKebabCase(name) {
    return name.replace(/[A-Z]/g, function (letter) { return '-' + letter.toLowerCase(); });
  }

  function toCamelCase(name) {
    return name.replace(/-([a-z])/g, function (_, letter) { return letter.toUpperCase(); });
  }

  function Style(cssText) {
    this.cssText = cssText || '';
  }

  Style.prototype = {
    get cssText() {
      var self = this;
      return Object.keys(this).filter(function (name) {
        return self[name] !== '' && self[name] !== null;
      }).map(function (name) {
        return toKebabCase(name) + ': ' + self[name];
      }).join('; ');
    },
    set cssText(text) {
      var self = this;
      Object.keys(this).forEach(function (name) { delete self[name]; });
      text.split(';').forEach(function (declaration) {
        var colon = declaration.indexOf(':');
        if (colon > 0) {
          self[toCamelCase(declaration.slice(0, colon).trim())] = declaration.slice(colon + 1).trim();
        }
      });
    },
    setProperty: function (name, value) {
      this[toCamelCase(name)] = String(value);
    },
    removeProperty: function (name) {
      delete this[toCamelCase(name)];
    },
    getPropertyValue: function (name) {
      return this[toCamelCase(name)] || '';
    }
  };

  function watchStyle(style) {
    return new Proxy(style, {
      get: function (target, name) {
        var value = target[name];
        return value === undefined && typeof name === 'string' ? '' : value;
      },
      set: function (target, name, value) {
        target[name] = value;
        markDirty();
        return true;
      },
      deleteProperty: function (target, name) {
        delete target[name];
        markDirty();
        return true;
      }
    });
  }

  function dataAttributeName(name) {
    return 'data-' + toKebabCase(String(name));
  }

  function createDataset(element) {
    return new Proxy({}, {
      get: function (_, name) {
        var value = typeof name === 'string' ? element.getAttribute(dataAttributeName(name)) : null;
        return value === null ? undefined : value;
      },
      set: function (_, name, value) {
        element.setAttribute(dataAttributeName(name), value);
        return true;
      },
      has: function (_, name) {
        return element.hasAttribute(dataAttributeName(name));
      },
      deleteProperty: function (_, name) {
        element.removeAttribute(dataAttributeName(name));
        return true;
      }
    });
  }

  function ClassList(element) {
    this._element = element;
  }

  ClassList.prototype = {
    _names: function () {
      return this._element.className.split(/\s+/).filter(Boolean);
    },
    contains: function (name) {
      return this._names().indexOf(name) >= 0;
    },
    add: function () {
      var names = this._names();
      Array.prototype.forEach.call(arguments, function (name) {
        if (names.indexOf(name) < 0) {
          names.push(name);
        }
      });
      this._element.className = names.join(' ');
    },
    remove: function () {
      var removed = Array.prototype.slice.call(arguments);
      this._element.className = this._names().filter(function (name) {
        return removed.indexOf(name) < 0;
      }).join(' ');
    },
    toggle: function (name, force) {
      var shouldAdd = force === undefined ? !this.contains(name) : force;
      if (shouldAdd) {
        this.add(name);
      } else {
        this.remove(name);
      }
      return shouldAdd;
    }
  };

  function Event(type, init) {
    this.type = type;
    this.bubbles = !!(init && init.bubbles);
    this.cancelable = !!(init && init.cancelable);
    this.detail = init && init.detail;
    this.defaultPrevented = false;
    this.target = null;
    this.currentTarget = null;
    this._stopped = false;
  }

  Event.prototype = {
    preventDefault: function () {
      this.defaultPrevented = true;
    },
    stopPropagation: function () {
      this._stopped = true;
    },
    stopImmediatePropagation: function () {
      this._stopped = true;
    }
  };

  function isTextField(element) {
    if (element.localName === 'textarea') {
      return true;
    }
    var type = (element.getAttribute('type') || '').toLowerCase();
    return element.localName === 'input' && TEXT_INPUT_TYPES.indexOf(type) >= 0;
  }

  function focusElement(element) {
    if (focusedElement === element) {
      return;
    }
    blurFocused();
    focusedElement = element;
    element.dispatchEvent(new Event('focus'));
    element.dispatchEvent(new Event('focusin', { bubbles: true }));
    markDirty();
  }

  function blurFocused() {
    var element = focusedElement;
    if (!element) {
      return;
    }
    focusedElement = null;
    element.dispatchEvent(new Event('blur'));
    element.dispatchEvent(new Event('focusout', { bubbles: true }));
    markDirty();
  }

  function isSubmitButton(control) {
    var type = (control.getAttribute('type') || '').toLowerCase();
    if (control.localName === 'button') {
      return type === '' || type === 'submit';
    }
    return control.localName === 'input' && (type === 'submit' || type === 'image');
  }

  function formFields(form, submitter) {
    var fields = [];
    form.querySelectorAll('input, textarea, select, button').forEach(function (control) {
      var name = control.getAttribute('name');
      var type = (control.getAttribute('type') || '').toLowerCase();
      var isButton = control.localName === 'button' || ['submit', 'button', 'reset', 'image'].indexOf(type) >= 0;
      if (!name || control.hasAttribute('disabled') || type === 'file' || (isButton && control !== submitter)) {
        return;
      }
      var isBox = type === 'checkbox' || type === 'radio';
      if (isBox && !control.checked) {
        return;
      }
      fields.push([name, isBox && !control.hasAttribute('value') ? 'on' : control.value]);
    });
    return fields;
  }

  function encodeFormValue(text) {
    return encodeURIComponent(text).replace(/%20/g, '+');
  }

  function submitForm(form, submitter) {
    var formAttribute = function (name) {
      return (submitter && submitter.getAttribute('form' + name)) || form.getAttribute(name);
    };
    var method = (formAttribute('method') || 'get').toLowerCase();
    var action = formAttribute('action') || currentUrl;
    var body = formFields(form, submitter).map(function (pair) {
      return encodeFormValue(pair[0]) + '=' + encodeFormValue(pair[1]);
    }).join('&');
    if (method === 'post') {
      __snagSubmit(String(action), body);
    } else {
      navigate(String(action).replace(/[?#].*$/, '') + '?' + body);
    }
  }

  function requestSubmit(form, submitter) {
    var event = new Event('submit', { bubbles: true, cancelable: true });
    event.submitter = submitter || null;
    if (form.dispatchEvent(event)) {
      submitForm(form, submitter);
    }
  }

  function labelledControl(target) {
    var label = target.closest('label');
    if (!label) {
      return null;
    }
    var id = label.getAttribute('for');
    return id ? document.getElementById(id) : label.querySelector('input, textarea, select, button');
  }

  function toggleBox(box) {
    var type = (box.getAttribute('type') || '').toLowerCase();
    if (type === 'radio') {
      var name = box.getAttribute('name');
      var scope = box.closest('form') || document;
      scope.querySelectorAll('input[type=radio]').forEach(function (other) {
        if (other !== box && name && other.getAttribute('name') === name) {
          other.checked = false;
        }
      });
      box.checked = true;
    } else {
      box.checked = !box.checked;
    }
    box.dispatchEvent(new Event('input', { bubbles: true }));
    box.dispatchEvent(new Event('change', { bubbles: true }));
  }

  function isBox(control) {
    var type = (control.getAttribute('type') || '').toLowerCase();
    return control.localName === 'input' && (type === 'checkbox' || type === 'radio');
  }

  function activate(target) {
    var control = target.closest('input, textarea, button, select') || labelledControl(target);
    if (control && isBox(control)) {
      blurFocused();
      toggleBox(control);
      return;
    }
    if (control && isTextField(control)) {
      focusElement(control);
      return;
    }
    blurFocused();
    var form = control && control.closest('form');
    if (form && isSubmitButton(control)) {
      requestSubmit(form, control);
    }
  }

  function editFocused(edit) {
    focusedElement.value = edit(focusedElement.value);
    focusedElement.dispatchEvent(new Event('input', { bubbles: true }));
  }

  function keyEvent(type, key) {
    var event = new Event(type, { bubbles: true, cancelable: true });
    event.key = key;
    event.code = key.length === 1 ? 'Key' + key.toUpperCase() : key;
    event.keyCode = { Enter: 13, Escape: 27, Backspace: 8, Tab: 9 }[key] || key.toUpperCase().charCodeAt(0);
    event.which = event.keyCode;
    return event;
  }

  function boxOf(element) {
    return boxes[element._id] || { x: 0, y: 0, width: 0, height: 0 };
  }

  function isViewportElement(element) {
    return element === document.documentElement || element === document.body;
  }

  function scrollWindowTo(y) {
    __snagScrollTo(String(Math.max(0, Number(y) || 0)));
  }

  function inlineHandler(node, type) {
    if (typeof node['on' + type] === 'function') {
      return node['on' + type];
    }
    var source = node.nodeType === 1 && node.getAttribute('on' + type);
    return source ? new Function('event', source) : null;
  }

  function invokeListeners(node, event) {
    event.currentTarget = node;
    var listeners = ((node._listeners && node._listeners[event.type]) || []).slice();
    var handler = inlineHandler(node, event.type);
    if (handler) {
      listeners.push(handler);
    }
    listeners.forEach(function (listener) {
      try {
        if (typeof listener === 'function') {
          if (listener.call(node, event) === false) {
            event.preventDefault();
          }
        } else if (listener && typeof listener.handleEvent === 'function') {
          listener.handleEvent(event);
        }
      } catch (error) {
        __snagLog('listener error:', error && error.stack || error);
      }
    });
  }

  var EventTargetMembers = {
    addEventListener: function (type, listener) {
      this._listeners = this._listeners || {};
      (this._listeners[type] = this._listeners[type] || []).push(listener);
    },
    removeEventListener: function (type, listener) {
      var listeners = this._listeners && this._listeners[type];
      if (listeners && listeners.indexOf(listener) >= 0) {
        listeners.splice(listeners.indexOf(listener), 1);
      }
    },
    dispatchEvent: function (event) {
      event.target = this;
      var path = [this];
      if (event.bubbles) {
        for (var node = this.parentNode; node; node = node.parentNode) {
          path.push(node);
        }
        if (path[path.length - 1] === document) {
          path.push(global);
        }
      }
      for (var index = 0; index < path.length && !event._stopped; index++) {
        invokeListeners(path[index], event);
      }
      return !event.defaultPrevented;
    }
  };

  var NodePrototype = extend(Object.prototype, EventTargetMembers);
  NodePrototype = extend(NodePrototype, {
    get firstChild() {
      return this.childNodes[0] || null;
    },
    get lastChild() {
      return this.childNodes[this.childNodes.length - 1] || null;
    },
    get nextSibling() {
      return sibling(this, 1);
    },
    get previousSibling() {
      return sibling(this, -1);
    },
    get nextElementSibling() {
      return elementSibling(this, 1);
    },
    get previousElementSibling() {
      return elementSibling(this, -1);
    },
    get firstElementChild() {
      return this.children[0] || null;
    },
    get lastElementChild() {
      var children = this.children;
      return children[children.length - 1] || null;
    },
    get childElementCount() {
      return this.children.length;
    },
    get parentElement() {
      return this.parentNode && this.parentNode.nodeType === 1 ? this.parentNode : null;
    },
    get ownerDocument() {
      return document;
    },
    get textContent() {
      return this.childNodes.map(function (child) { return child.textContent; }).join('');
    },
    set textContent(text) {
      var self = this;
      this.childNodes.slice().forEach(function (child) { self.removeChild(child); });
      if (text !== '' && text !== null && text !== undefined) {
        this.appendChild(document.createTextNode(String(text)));
      }
    },
    appendChild: function (child) {
      return this.insertBefore(child, null);
    },
    insertBefore: function (child, reference) {
      if (child.nodeType === 11) {
        child.childNodes.slice().forEach(function (fragmentChild) {
          this.insertBefore(fragmentChild, reference);
        }, this);
        return child;
      }
      detach(child);
      var index = reference ? this.childNodes.indexOf(reference) : -1;
      if (index < 0) {
        this.childNodes.push(child);
      } else {
        this.childNodes.splice(index, 0, child);
      }
      child.parentNode = this;
      markDirty();
      queueScripts(child);
      return child;
    },
    removeChild: function (child) {
      detach(child);
      return child;
    },
    replaceChild: function (child, old) {
      this.insertBefore(child, old);
      detach(old);
      return old;
    },
    remove: function () {
      detach(this);
    },
    contains: function (node) {
      for (; node; node = node.parentNode) {
        if (node === this) {
          return true;
        }
      }
      return false;
    },
    append: function () {
      toNodes(arguments).forEach(function (node) { this.appendChild(node); }, this);
    },
    prepend: function () {
      var reference = this.firstChild;
      toNodes(arguments).forEach(function (node) { this.insertBefore(node, reference); }, this);
    },
    before: function () {
      toNodes(arguments).forEach(function (node) { this.parentNode.insertBefore(node, this); }, this);
    },
    after: function () {
      var reference = this.nextSibling;
      toNodes(arguments).forEach(function (node) { this.parentNode.insertBefore(node, reference); }, this);
    },
    hasChildNodes: function () {
      return this.childNodes.length > 0;
    },
    querySelectorAll: function (selector) {
      return collect(this, function (element) { return matchesSelector(element, selector); });
    },
    querySelector: function (selector) {
      return this.querySelectorAll(selector)[0] || null;
    },
    getElementsByTagName: function (tag) {
      var name = tag.toLowerCase();
      return collect(this, function (element) { return name === '*' || element.localName === name; });
    },
    getElementsByClassName: function (names) {
      var wanted = names.split(/\s+/).filter(Boolean);
      return collect(this, function (element) {
        return wanted.every(function (name) { return element.classList.contains(name); });
      });
    },
    get children() {
      return this.childNodes.filter(function (child) { return child.nodeType === 1; });
    }
  });

  var TextPrototype = extend(NodePrototype, {
    nodeType: 3,
    nodeName: '#text',
    get textContent() {
      return this.data;
    },
    set textContent(text) {
      this.data = String(text);
      markDirty();
    },
    get nodeValue() {
      return this.data;
    },
    set nodeValue(text) {
      this.textContent = text;
    },
    cloneNode: function () {
      return document.createTextNode(this.data);
    }
  });

  var ElementPrototype = extend(NodePrototype, {
    nodeType: 1,
    get tagName() {
      return this.localName.toUpperCase();
    },
    get nodeName() {
      return this.tagName;
    },
    getAttribute: function (name) {
      if (name === 'style' && this._style) {
        return this._style.cssText;
      }
      var value = this._attributes[name.toLowerCase()];
      return value === undefined ? null : value;
    },
    setAttribute: function (name, value) {
      if (name === 'style') {
        this._style = null;
      }
      this._attributes[name.toLowerCase()] = String(value);
      markDirty();
    },
    removeAttribute: function (name) {
      if (name === 'style') {
        this._style = null;
      }
      delete this._attributes[name.toLowerCase()];
      markDirty();
    },
    hasAttribute: function (name) {
      return this.getAttribute(name) !== null;
    },
    get id() {
      return this.getAttribute('id') || '';
    },
    set id(value) {
      this.setAttribute('id', value);
    },
    get className() {
      return this.getAttribute('class') || '';
    },
    set className(value) {
      this.setAttribute('class', value);
    },
    get classList() {
      return new ClassList(this);
    },
    get style() {
      if (!this._style) {
        this._style = watchStyle(new Style(this._attributes.style));
      }
      return this._style;
    },
    get dataset() {
      return createDataset(this);
    },
    get checked() {
      return this.hasAttribute('checked');
    },
    set checked(isChecked) {
      if (isChecked) {
        this.setAttribute('checked', '');
      } else {
        this.removeAttribute('checked');
      }
    },
    get disabled() {
      return this.hasAttribute('disabled');
    },
    set disabled(isDisabled) {
      if (isDisabled) {
        this.setAttribute('disabled', '');
      } else {
        this.removeAttribute('disabled');
      }
    },
    get hidden() {
      return this.hasAttribute('hidden');
    },
    set hidden(isHidden) {
      if (isHidden) {
        this.setAttribute('hidden', '');
      } else {
        this.removeAttribute('hidden');
      }
    },
    get value() {
      if (this.localName === 'textarea') {
        return this.textContent;
      }
      if (this.localName === 'select') {
        var options = this.querySelectorAll('option');
        var chosen = options.filter(function (option) { return option.hasAttribute('selected'); })[0] || options[0];
        return chosen ? chosen.value : '';
      }
      if (this.localName === 'option' && !this.hasAttribute('value')) {
        return this.textContent.trim();
      }
      return this.getAttribute('value') || '';
    },
    set value(text) {
      if (this.localName === 'textarea') {
        this.textContent = text;
      } else {
        this.setAttribute('value', text);
      }
    },
    get href() {
      return this.getAttribute('href') || '';
    },
    set href(url) {
      this.setAttribute('href', url);
    },
    get src() {
      return this.getAttribute('src') || '';
    },
    set src(url) {
      this.setAttribute('src', url);
    },
    get outerHTML() {
      return serialize(this, false);
    },
    get innerHTML() {
      return serializeChildren(this, false);
    },
    set innerHTML(markup) {
      var self = this;
      this.childNodes.slice().forEach(function (child) { self.removeChild(child); });
      parseFragment(markup).forEach(function (child) { self.appendChild(child); });
    },
    insertAdjacentHTML: function (position, markup) {
      var where = String(position).toLowerCase();
      var parent = where === 'beforebegin' || where === 'afterend' ? this.parentNode : this;
      var references = { beforebegin: this, afterbegin: this.firstChild, beforeend: null, afterend: this.nextSibling };
      var reference = references[where];
      parseFragment(markup).forEach(function (node) { parent.insertBefore(node, reference); });
    },
    get innerText() {
      return this.textContent;
    },
    set innerText(text) {
      this.textContent = text;
    },
    matches: function (selector) {
      return matchesSelector(this, selector);
    },
    closest: function (selector) {
      for (var node = this; node && node.nodeType === 1; node = node.parentNode) {
        if (matchesSelector(node, selector)) {
          return node;
        }
      }
      return null;
    },
    cloneNode: function (deep) {
      var copy = document.createElement(this.localName);
      Object.keys(this._attributes).forEach(function (name) {
        copy._attributes[name] = this._attributes[name];
      }, this);
      if (deep) {
        this.childNodes.forEach(function (child) { copy.appendChild(child.cloneNode(true)); });
      }
      return copy;
    },
    get elements() {
      return this.querySelectorAll('input, textarea, select, button');
    },
    submit: function () {
      submitForm(this, null);
    },
    requestSubmit: function (submitter) {
      requestSubmit(this, submitter);
    },
    getBoundingClientRect: function () {
      var box = boxOf(this);
      var top = box.y - viewport.scrollY;
      return {
        x: box.x,
        y: top,
        left: box.x,
        top: top,
        right: box.x + box.width,
        bottom: top + box.height,
        width: box.width,
        height: box.height
      };
    },
    getClientRects: function () {
      return [this.getBoundingClientRect()];
    },
    get offsetWidth() {
      return boxOf(this).width;
    },
    get offsetHeight() {
      return boxOf(this).height;
    },
    get offsetTop() {
      return boxOf(this).y;
    },
    get offsetLeft() {
      return boxOf(this).x;
    },
    get offsetParent() {
      return this.parentElement;
    },
    get clientWidth() {
      return isViewportElement(this) ? viewport.width : boxOf(this).width;
    },
    get clientHeight() {
      return isViewportElement(this) ? viewport.height : boxOf(this).height;
    },
    get scrollWidth() {
      return boxOf(this).width;
    },
    get scrollHeight() {
      return isViewportElement(this) ? viewport.pageHeight : boxOf(this).height;
    },
    get scrollTop() {
      return isViewportElement(this) ? viewport.scrollY : 0;
    },
    set scrollTop(y) {
      if (isViewportElement(this)) {
        scrollWindowTo(y);
      }
    },
    scrollIntoView: function () {
      scrollWindowTo(boxOf(this).y);
    },
    focus: function () {
      if (isTextField(this)) {
        focusElement(this);
      }
    },
    blur: function () {
      if (focusedElement === this) {
        blurFocused();
      }
    },
    click: function () {
      if (this.dispatchEvent(new Event('click', { bubbles: true, cancelable: true }))) {
        activate(this);
      }
    }
  });

  var FragmentPrototype = extend(NodePrototype, {
    nodeType: 11,
    nodeName: '#document-fragment'
  });

  var URL_PATTERN = /^(\w+:)\/\/([^\/:?#]*)(:\d+)?([^?#]*)(\?[^#]*)?(#.*)?/;
  var currentUrl = '';

  function urlPart(index) {
    return (URL_PATTERN.exec(currentUrl) || [])[index] || '';
  }

  function navigate(url) {
    __snagNavigate(String(url));
  }

  var location = {
    get href() {
      return currentUrl;
    },
    set href(url) {
      navigate(url);
    },
    get protocol() {
      return urlPart(1);
    },
    get hostname() {
      return urlPart(2);
    },
    get host() {
      return urlPart(2) + urlPart(3);
    },
    get port() {
      return urlPart(3).slice(1);
    },
    get origin() {
      return urlPart(1) + '//' + urlPart(2) + urlPart(3);
    },
    get pathname() {
      return urlPart(4) || '/';
    },
    get search() {
      return urlPart(5);
    },
    get hash() {
      return urlPart(6);
    },
    set hash(fragment) {
      navigate(currentUrl.replace(/#.*$/, '') + '#' + String(fragment).replace(/^#/, ''));
    },
    assign: navigate,
    replace: navigate,
    reload: function () {
      navigate(currentUrl);
    },
    toString: function () {
      return currentUrl;
    }
  };

  var historyStates = {};

  function recordHistoryEntry(state, url, isReplacement) {
    history.state = state === undefined ? null : state;
    var target = url === undefined || url === null ? currentUrl : String(url);
    __snagPushUrl(target, isReplacement ? 'replace' : 'push');
  }

  var history = {
    length: 1,
    state: null,
    pushState: function (state, title, url) {
      recordHistoryEntry(state, url, false);
    },
    replaceState: function (state, title, url) {
      recordHistoryEntry(state, url, true);
    },
    back: function () {
      __snagTraverse('-1');
    },
    forward: function () {
      __snagTraverse('1');
    },
    go: function (step) {
      if (step) {
        __snagTraverse(String(step));
      } else {
        location.reload();
      }
    }
  };

  var DocumentPrototype = extend(NodePrototype, {
    nodeType: 9,
    nodeName: '#document',
    readyState: 'loading',
    cookie: '',
    location: location,
    get documentElement() {
      return this.children[0] || null;
    },
    get head() {
      var head = this.querySelector('head');
      var root = this.documentElement;
      if (!head && root) {
        head = this.createElement('head');
        root.insertBefore(head, root.firstChild);
      }
      return head;
    },
    get body() {
      return this.querySelector('body');
    },
    get title() {
      var title = this.querySelector('title');
      return title ? title.textContent.trim() : '';
    },
    set title(text) {
      var title = this.querySelector('title');
      if (title) {
        title.textContent = text;
      }
    },
    get defaultView() {
      return global;
    },
    get activeElement() {
      return focusedElement || this.body;
    },
    createElement: function (tag) {
      var element = register(Object.create(ElementPrototype));
      element.localName = String(tag).toLowerCase();
      element._attributes = {};
      element._style = null;
      return element;
    },
    createElementNS: function (_, tag) {
      return this.createElement(tag);
    },
    createTextNode: function (text) {
      var node = register(Object.create(TextPrototype));
      node.data = String(text);
      return node;
    },
    createDocumentFragment: function () {
      return register(Object.create(FragmentPrototype));
    },
    createEvent: function () {
      var event = new Event('');
      event.initEvent = function (type, bubbles, cancelable) {
        this.type = type;
        this.bubbles = bubbles;
        this.cancelable = cancelable;
      };
      return event;
    },
    getElementById: function (id) {
      return this.querySelector('#' + id);
    },
    implementation: {
      createHTMLDocument: function (title) {
        return createBlankDocument(title);
      },
      hasFeature: function () {
        return true;
      }
    }
  });

  function createBlankDocument(title) {
    var blank = register(Object.create(DocumentPrototype));
    var root = blank.createElement('html');
    root.appendChild(blank.createElement('head'));
    root.appendChild(blank.createElement('body'));
    blank.appendChild(root);
    if (title !== undefined) {
      var titleElement = blank.createElement('title');
      titleElement.textContent = String(title);
      blank.head.appendChild(titleElement);
    }
    blank.readyState = 'complete';
    return blank;
  }

  function DOMParser() {}

  DOMParser.prototype.parseFromString = function (markup) {
    var parsed = createBlankDocument();
    var root = parsed.documentElement;
    parseFragment(markup).forEach(function (node) {
      var tag = node.localName;
      if (tag === 'html') {
        parsed.replaceChild(node, root);
        root = node;
      } else if (tag === 'head' || tag === 'body') {
        root.replaceChild(node, parsed[tag]);
      } else if (tag === 'title' || tag === 'meta' || tag === 'link' || tag === 'style') {
        parsed.head.appendChild(node);
      } else {
        parsed.body.appendChild(node);
      }
    });
    return parsed;
  };

  function domType(name, prototype) {
    var constructor = function () {
      throw new TypeError('Illegal constructor');
    };
    constructor.prototype = prototype;
    Object.defineProperty(prototype, 'constructor', { value: constructor, configurable: true, writable: true });
    global[name] = constructor;
    return constructor;
  }

  var document = register(Object.create(DocumentPrototype));

  var pendingRequests = {};
  var nextRequestId = 1;

  function sendRequest(method, url, headers, body, handler) {
    var id = nextRequestId++;
    pendingRequests[id] = handler;
    var headerLines = headers.entries().map(function (pair) { return pair[0] + ': ' + pair[1]; }).join('\n');
    __snagRequest(String(id), method, String(url), headerLines, body === null || body === undefined ? '' : String(body));
  }

  function Headers(init) {
    this._pairs = [];
    if (init instanceof Headers) {
      init = init.entries();
    }
    if (Array.isArray(init)) {
      init.forEach(function (pair) { this.append(pair[0], pair[1]); }, this);
    } else if (init) {
      Object.keys(init).forEach(function (name) { this.append(name, init[name]); }, this);
    }
  }

  Headers.prototype = {
    append: function (name, value) {
      this._pairs.push([String(name).toLowerCase(), String(value)]);
    },
    set: function (name, value) {
      this.delete(name);
      this.append(name, value);
    },
    delete: function (name) {
      var key = String(name).toLowerCase();
      this._pairs = this._pairs.filter(function (pair) { return pair[0] !== key; });
    },
    get: function (name) {
      var key = String(name).toLowerCase();
      var values = this._pairs.filter(function (pair) { return pair[0] === key; }).map(function (pair) { return pair[1]; });
      return values.length ? values.join(', ') : null;
    },
    has: function (name) {
      return this.get(name) !== null;
    },
    entries: function () {
      return this._pairs.slice();
    },
    forEach: function (callback, self) {
      this._pairs.forEach(function (pair) { callback.call(self, pair[1], pair[0], this); }, this);
    }
  };

  function Response(body, init) {
    init = init || {};
    this._body = body === null || body === undefined ? '' : String(body);
    this.status = init.status === undefined ? 200 : init.status;
    this.statusText = init.statusText || '';
    this.ok = this.status >= 200 && this.status < 300;
    this.url = init.url || '';
    this.headers = new Headers(init.headers);
    this.redirected = false;
    this.type = 'basic';
    this.bodyUsed = false;
  }

  Response.prototype = {
    text: function () {
      this.bodyUsed = true;
      return Promise.resolve(this._body);
    },
    json: function () {
      return this.text().then(JSON.parse);
    },
    clone: function () {
      return new Response(this._body, this);
    }
  };

  function fetch(input, init) {
    init = init || {};
    var url = typeof input === 'object' && input.url ? input.url : String(input);
    var method = String(init.method || 'GET').toUpperCase();
    return new Promise(function (resolve, reject) {
      sendRequest(method, url, new Headers(init.headers), init.body, {
        finish: function (status, responseUrl, headers, text) {
          resolve(new Response(text, { status: status, url: responseUrl, headers: headers }));
        },
        fail: function () {
          reject(new TypeError('Failed to fetch'));
        }
      });
    });
  }

  function XMLHttpRequest() {
    this.readyState = 0;
    this.status = 0;
    this.statusText = '';
    this.responseText = '';
    this.response = '';
    this.responseType = '';
    this.responseURL = '';
    this.timeout = 0;
    this.withCredentials = false;
    this.upload = extend(Object.prototype, EventTargetMembers);
    this._requestHeaders = new Headers();
    this._responseHeaders = new Headers();
  }

  XMLHttpRequest.prototype = extend(extend(Object.prototype, EventTargetMembers), {
    open: function (method, url) {
      this._method = String(method).toUpperCase();
      this._url = String(url);
      this._isAborted = false;
      this._setReadyState(1);
    },
    setRequestHeader: function (name, value) {
      this._requestHeaders.append(name, value);
    },
    send: function (body) {
      var request = this;
      sendRequest(this._method, this._url, this._requestHeaders, body, {
        finish: function (status, responseUrl, headers, text) {
          request._finish(status, responseUrl, headers, text);
        },
        fail: function () {
          request._fire('error');
          request._fire('loadend');
        }
      });
    },
    abort: function () {
      this._isAborted = true;
    },
    getResponseHeader: function (name) {
      return this._responseHeaders.get(name);
    },
    getAllResponseHeaders: function () {
      return this._responseHeaders.entries().map(function (pair) { return pair[0] + ': ' + pair[1]; }).join('\r\n');
    },
    overrideMimeType: function () {},
    _finish: function (status, responseUrl, headers, text) {
      if (this._isAborted) {
        return;
      }
      this.status = status;
      this.responseURL = responseUrl;
      this._responseHeaders = new Headers(headers);
      this.responseText = text;
      this.response = text;
      if (this.responseType === 'json') {
        try {
          this.response = JSON.parse(text);
        } catch (error) {
          this.response = null;
        }
      }
      this._setReadyState(2);
      this._setReadyState(3);
      this._setReadyState(4);
      this._fire('load');
      this._fire('loadend');
    },
    _setReadyState: function (state) {
      this.readyState = state;
      this._fire('readystatechange');
    },
    _fire: function (type) {
      this.dispatchEvent(new Event(type));
    }
  });
  ['UNSENT', 'OPENED', 'HEADERS_RECEIVED', 'LOADING', 'DONE'].forEach(function (name, state) {
    XMLHttpRequest[name] = state;
    XMLHttpRequest.prototype[name] = state;
  });

  var storage = {
    _items: {},
    getItem: function (key) {
      return this._items.hasOwnProperty(key) ? this._items[key] : null;
    },
    setItem: function (key, value) {
      this._items[key] = String(value);
    },
    removeItem: function (key) {
      delete this._items[key];
    },
    clear: function () {
      this._items = {};
    }
  };

  Object.keys(EventTargetMembers).forEach(function (name) {
    global[name] = EventTargetMembers[name];
  });

  global.window = global;
  global.self = global;
  global.document = document;
  global.location = location;
  global.history = history;
  global.open = function (url) {
    navigate(url);
    return null;
  };
  global.navigator = { userAgent: 'snag/0.4', language: 'en-US', languages: ['en-US'], platform: 'MacIntel' };
  global.localStorage = storage;
  global.sessionStorage = Object.create(storage);
  global.Event = Event;
  global.fetch = fetch;
  global.Headers = Headers;
  global.Response = Response;
  global.XMLHttpRequest = XMLHttpRequest;
  global.CustomEvent = Event;
  global.MouseEvent = Event;
  global.KeyboardEvent = Event;
  global.DOMParser = DOMParser;
  domType('EventTarget', NodePrototype);
  var NodeType = domType('Node', NodePrototype);
  NodeType.ELEMENT_NODE = 1;
  NodeType.TEXT_NODE = 3;
  NodeType.COMMENT_NODE = 8;
  NodeType.DOCUMENT_NODE = 9;
  NodeType.DOCUMENT_FRAGMENT_NODE = 11;
  domType('Element', ElementPrototype);
  domType('HTMLElement', ElementPrototype);
  domType('Text', TextPrototype);
  domType('CharacterData', TextPrototype);
  domType('DocumentFragment', FragmentPrototype);
  domType('Document', DocumentPrototype);
  domType('HTMLDocument', DocumentPrototype);
  global.console = {
    log: __snagLog,
    info: __snagLog,
    warn: __snagLog,
    error: __snagLog,
    debug: function () {}
  };
  global.setTimeout = function (callback, delay) {
    return addTimer(callback, delay, Array.prototype.slice.call(arguments, 2), false);
  };
  global.setInterval = function (callback, delay) {
    return addTimer(callback, delay, Array.prototype.slice.call(arguments, 2), true);
  };
  global.clearTimeout = clearTimer;
  global.clearInterval = clearTimer;
  global.requestAnimationFrame = function (callback) {
    return addTimer(function () { callback(Date.now()); }, 16, [], false);
  };
  global.cancelAnimationFrame = clearTimer;
  global.alert = function (message) {
    __snagLog('alert:', message);
  };
  global.getComputedStyle = function (element) {
    return element.style;
  };
  global.matchMedia = function () {
    return { matches: false, addListener: function () {}, removeListener: function () {} };
  };
  ['innerWidth', 'outerWidth'].forEach(function (name) {
    Object.defineProperty(global, name, { get: function () { return viewport.width; } });
  });
  ['innerHeight', 'outerHeight'].forEach(function (name) {
    Object.defineProperty(global, name, { get: function () { return viewport.height; } });
  });
  ['scrollY', 'pageYOffset'].forEach(function (name) {
    Object.defineProperty(global, name, { get: function () { return viewport.scrollY; } });
  });
  global.scrollX = 0;
  global.pageXOffset = 0;
  global.scrollTo = function (x, y) {
    scrollWindowTo(typeof x === 'object' ? x.top : y);
  };
  global.scroll = global.scrollTo;
  global.scrollBy = function (x, y) {
    scrollWindowTo(viewport.scrollY + (typeof x === 'object' ? x.top || 0 : y));
  };
  global.devicePixelRatio = 1;

  global.__snag = {
    load: function (tree, url) {
      currentUrl = url;
      document.appendChild(adopt(tree));
      markDirty();
    },
    ready: function () {
      document.readyState = 'complete';
      document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }));
      global.dispatchEvent(new Event('load'));
    },
    tick: function () {
      runDueTimers();
    },
    click: function (id) {
      var target = nodesById[id];
      if (!target) {
        return '';
      }
      var event = new Event('click', { bubbles: true, cancelable: true });
      target.dispatchEvent(event);
      if (event.defaultPrevented) {
        return 'prevented';
      }
      activate(target);
      return '';
    },
    hasFocusedField: function () {
      return focusedElement !== null;
    },
    typeText: function (text) {
      if (focusedElement && focusedElement.dispatchEvent(keyEvent('keydown', text))) {
        editFocused(function (value) { return value + text; });
      }
    },
    pressKey: function (key) {
      var target = focusedElement || document.body || document;
      if (!target.dispatchEvent(keyEvent('keydown', key)) || !focusedElement) {
        return;
      }
      var form = focusedElement.closest('form');
      if (key === 'Backspace') {
        editFocused(function (value) { return value.slice(0, -1); });
      } else if (key === 'Escape') {
        blurFocused();
      } else if (key === 'Enter' && focusedElement.localName === 'textarea') {
        editFocused(function (value) { return value + '\n'; });
      } else if (key === 'Enter' && form) {
        requestSubmit(form, null);
      }
    },
    setLayout: function (width, height, pageHeight, encodedBoxes) {
      viewport.width = width;
      viewport.height = height;
      viewport.pageHeight = pageHeight;
      boxes = {};
      encodedBoxes.split(';').forEach(function (entry) {
        var fields = entry.split(',').map(Number);
        boxes[fields[0]] = { x: fields[1], y: fields[2], width: fields[3], height: fields[4] };
      });
    },
    setScroll: function (y) {
      viewport.scrollY = y;
      document.dispatchEvent(new Event('scroll'));
      global.dispatchEvent(new Event('scroll'));
    },
    rememberState: function (url) {
      historyStates[url] = history.state;
    },
    popState: function (url) {
      __snag.setUrl(url);
      history.state = historyStates.hasOwnProperty(url) ? historyStates[url] : null;
      var event = new Event('popstate');
      event.state = history.state;
      global.dispatchEvent(event);
    },
    setUrl: function (url) {
      currentUrl = url;
    },
    enterScript: function (id) {
      document.currentScript = nodesById[id] || null;
    },
    leaveScript: function (id, hasLoaded) {
      document.currentScript = null;
      var script = nodesById[id];
      if (script && script.getAttribute('src')) {
        script.dispatchEvent(new Event(hasLoaded ? 'load' : 'error'));
      }
    },
    requestDone: function (id, status, url, headers, text) {
      var handler = pendingRequests[id];
      delete pendingRequests[id];
      if (handler) {
        handler.finish(status, url, headers, text);
      }
    },
    requestFailed: function (id) {
      var handler = pendingRequests[id];
      delete pendingRequests[id];
      if (handler) {
        handler.fail();
      }
    },
    takeChanges: function () {
      if (!dirty) {
        return '';
      }
      dirty = false;
      return serialize(document.documentElement, true);
    }
  };
})(this);
