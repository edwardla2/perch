import { test } from 'node:test';
import assert from 'node:assert/strict';
import { resolveInput } from '../src/navigation.js';
const search = q => 'https://www.google.com/search?q=' + encodeURIComponent(q);
for (const [input, expected] of [
  ['  ', null], ['github.com/edwardla2/perch', 'https://github.com/edwardla2/perch'],
  ['https://github.com/edwardla2/perch.git', 'https://github.com/edwardla2/perch.git'],
  ['www.example.com', 'https://www.example.com/'], ['localhost:3000', 'http://localhost:3000/'],
  ['http://127.0.0.1:8080', 'http://127.0.0.1:8080/'], ['example.com?q=a', 'https://example.com/?q=a'],
  ['127.0.0.1:5173/app', 'http://127.0.0.1:5173/app'], ['[::1]:8080', 'http://[::1]:8080/'],
  ['localhost.example.com', 'https://localhost.example.com/'],
  ['perch tabs', search('perch tabs')], ['javascript:alert(1)', search('javascript:alert(1)')],
  ['file:///etc/passwd', search('file:///etc/passwd')], ['data:text/html,hi', search('data:text/html,hi')],
  ['https://a:b@example.com/', search('https://a:b@example.com/')], ['https://', search('https://')],
  ['hello world.com', search('hello world.com')], ['example.com:99999', search('example.com:99999')],
  ['https://example.com/#test', 'https://example.com/#test'], ['  example.org  ', 'https://example.org/'],
]) test(input || 'empty', () => assert.equal(resolveInput(input), expected));
