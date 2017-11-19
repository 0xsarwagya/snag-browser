(function (global) {
  'use strict';

  var BASE64_ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  var URL_PATTERN = /^([a-z][a-z0-9+.-]*:)\/\/([^\/?#:]*)(?::(\d+))?([^?#]*)(\?[^#]*)?(#.*)?$/i;
  var DEFAULT_PORTS = { 'http:': '80', 'https:': '443' };
  var IDLE_DEADLINE_MS = 50;
  var startTime = Date.now();

  function decodeQueryPart(text) {
    return decodeURIComponent(text.replace(/\+/g, ' '));
  }

  function encodeQueryPart(text) {
    return encodeURIComponent(text).replace(/%20/g, '+');
  }

  function URLSearchParams(init) {
    this._pairs = [];
    if (typeof init === 'string') {
      init.replace(/^\?/, '').split('&').forEach(function (part) {
        if (part) {
          var index = part.indexOf('=');
          var name = index < 0 ? part : part.slice(0, index);
          var value = index < 0 ? '' : part.slice(index + 1);
          this._pairs.push([decodeQueryPart(name), decodeQueryPart(value)]);
        }
      }, this);
    } else if (init && typeof init === 'object') {
      Object.keys(init).forEach(function (name) {
        this._pairs.push([name, String(init[name])]);
      }, this);
    }
  }

  URLSearchParams.prototype = {
    get: function (name) {
      var pair = this._pairs.filter(function (entry) { return entry[0] === name; })[0];
      return pair ? pair[1] : null;
    },
    getAll: function (name) {
      return this._pairs.filter(function (entry) { return entry[0] === name; }).map(function (entry) { return entry[1]; });
    },
    has: function (name) {
      return this.get(name) !== null;
    },
    set: function (name, value) {
      this.delete(name);
      this.append(name, value);
    },
    append: function (name, value) {
      this._pairs.push([String(name), String(value)]);
    },
    delete: function (name) {
      this._pairs = this._pairs.filter(function (entry) { return entry[0] !== name; });
    },
    forEach: function (callback, thisArg) {
      this._pairs.forEach(function (entry) { callback.call(thisArg, entry[1], entry[0], this); }, this);
    },
    toString: function () {
      return this._pairs.map(function (entry) {
        return encodeQueryPart(entry[0]) + '=' + encodeQueryPart(entry[1]);
      }).join('&');
    }
  };

  function resolveUrl(href, base) {
    if (URL_PATTERN.test(href)) {
      return href;
    }
    var parts = URL_PATTERN.exec(base);
    if (!parts) {
      throw new TypeError('Invalid URL: ' + href);
    }
    var origin = parts[1] + '//' + parts[2] + (parts[3] ? ':' + parts[3] : '');
    if (href.indexOf('//') === 0) {
      return parts[1] + href;
    }
    if (href.charAt(0) === '/') {
      return origin + href;
    }
    if (href.charAt(0) === '?') {
      return origin + parts[4] + href;
    }
    if (href.charAt(0) === '#') {
      return origin + parts[4] + (parts[5] || '') + href;
    }
    var directory = parts[4].replace(/[^\/]*$/, '') || '/';
    return origin + directory + href;
  }

  function URL(href, base) {
    var absolute = base === undefined ? String(href) : resolveUrl(String(href), String(base));
    var parts = URL_PATTERN.exec(absolute);
    if (!parts) {
      throw new TypeError('Invalid URL: ' + href);
    }
    this.protocol = parts[1].toLowerCase();
    this.hostname = parts[2].toLowerCase();
    this.port = parts[3] && parts[3] !== DEFAULT_PORTS[this.protocol] ? parts[3] : '';
    this.pathname = parts[4] || '/';
    this.searchParams = new URLSearchParams(parts[5] || '');
    this.hash = parts[6] || '';
  }

  URL.prototype = {
    get host() {
      return this.hostname + (this.port ? ':' + this.port : '');
    },
    get origin() {
      return this.protocol + '//' + this.host;
    },
    get search() {
      var query = this.searchParams.toString();
      return query ? '?' + query : '';
    },
    set search(text) {
      this.searchParams = new URLSearchParams(String(text));
    },
    get href() {
      return this.origin + this.pathname + this.search + this.hash;
    },
    toString: function () {
      return this.href;
    },
    toJSON: function () {
      return this.href;
    }
  };

  function btoa(text) {
    var encoded = '';
    for (var index = 0; index < text.length; index += 3) {
      var chunk = (text.charCodeAt(index) << 16) | (text.charCodeAt(index + 1) << 8) | text.charCodeAt(index + 2);
      encoded += BASE64_ALPHABET.charAt((chunk >> 18) & 63) + BASE64_ALPHABET.charAt((chunk >> 12) & 63);
      encoded += index + 1 < text.length ? BASE64_ALPHABET.charAt((chunk >> 6) & 63) : '=';
      encoded += index + 2 < text.length ? BASE64_ALPHABET.charAt(chunk & 63) : '=';
    }
    return encoded;
  }

  function atob(encoded) {
    var clean = String(encoded).replace(/[\s=]/g, '');
    var decoded = '';
    var buffer = 0;
    var bits = 0;
    for (var index = 0; index < clean.length; index++) {
      buffer = (buffer << 6) | BASE64_ALPHABET.indexOf(clean.charAt(index));
      bits += 6;
      if (bits >= 8) {
        bits -= 8;
        decoded += String.fromCharCode((buffer >> bits) & 255);
      }
    }
    return decoded;
  }

  function TextEncoder() {}

  TextEncoder.prototype.encode = function (text) {
    var binary = unescape(encodeURIComponent(String(text || '')));
    var bytes = new Uint8Array(binary.length);
    for (var index = 0; index < binary.length; index++) {
      bytes[index] = binary.charCodeAt(index);
    }
    return bytes;
  };

  function TextDecoder() {}

  TextDecoder.prototype.decode = function (bytes) {
    var binary = Array.prototype.map.call(bytes || [], function (byte) { return String.fromCharCode(byte); }).join('');
    return decodeURIComponent(escape(binary));
  };

  function IntersectionObserver(callback) {
    this._callback = callback;
  }

  IntersectionObserver.prototype = {
    observe: function (target) {
      var observer = this;
      setTimeout(function () {
        var rect = target.getBoundingClientRect();
        observer._callback([{
          target: target,
          isIntersecting: true,
          intersectionRatio: 1,
          boundingClientRect: rect,
          intersectionRect: rect,
          time: performance.now()
        }], observer);
      }, 0);
    },
    unobserve: function () {},
    disconnect: function () {},
    takeRecords: function () {
      return [];
    }
  };

  function InertObserver() {}

  InertObserver.prototype = {
    observe: function () {},
    unobserve: function () {},
    disconnect: function () {},
    takeRecords: function () {
      return [];
    }
  };

  var customElementDefinitions = {};

  var customElements = {
    define: function (name, constructor) {
      customElementDefinitions[name] = constructor;
    },
    get: function (name) {
      return customElementDefinitions[name];
    },
    whenDefined: function () {
      return Promise.resolve();
    }
  };

  function createImage(width, height) {
    var image = document.createElement('img');
    if (width !== undefined) {
      image.setAttribute('width', String(width));
    }
    if (height !== undefined) {
      image.setAttribute('height', String(height));
    }
    return image;
  }

  global.URL = URL;
  global.URLSearchParams = URLSearchParams;
  global.btoa = btoa;
  global.atob = atob;
  global.TextEncoder = TextEncoder;
  global.TextDecoder = TextDecoder;
  global.IntersectionObserver = IntersectionObserver;
  global.ResizeObserver = InertObserver;
  global.MutationObserver = InertObserver;
  global.PerformanceObserver = InertObserver;
  global.customElements = customElements;
  global.Image = createImage;
  global.performance = {
    now: function () {
      return Date.now() - startTime;
    },
    mark: function () {},
    measure: function () {},
    getEntriesByName: function () {
      return [];
    },
    getEntriesByType: function () {
      return [];
    },
    timing: { navigationStart: startTime }
  };
  global.crypto = {
    getRandomValues: function (array) {
      for (var index = 0; index < array.length; index++) {
        array[index] = Math.floor(Math.random() * 256);
      }
      return array;
    }
  };
  global.requestIdleCallback = function (callback) {
    var deadlineAt = Date.now() + IDLE_DEADLINE_MS;
    return setTimeout(function () {
      callback({
        didTimeout: false,
        timeRemaining: function () {
          return Math.max(0, deadlineAt - Date.now());
        }
      });
    }, 1);
  };
  global.cancelIdleCallback = clearTimeout;
})(this);
