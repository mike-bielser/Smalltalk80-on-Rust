| v |
v _ OrderedCollection new.
v add: 0; add: 1; add: 7; add: -1; add: -7; add: 255; add: 256; add: 16383; add: -16384.
v add: 16384; add: 65535; add: 65536; add: 1000000; add: -1000000; add: 1073741823; add: 1073741824.
v add: 30 factorial; add: 31 factorial + 1; add: 30 factorial negated; add: (1 bitShift: 64); add: (1 bitShift: 64) - 1; add: (1 bitShift: 100) + 12345.
Smalltalk at: #IntTestValues put: v!
| f |
f _ FileStream fileNamed: 'ints.txt'.
IntTestValues do: [:a | IntTestValues do: [:b |
	f nextPutAll: (a + b) printString; space; nextPutAll: (a - b) printString; space; nextPutAll: (a * b) printString; space.
	f nextPutAll: (a < b) printString; space; nextPutAll: (a > b) printString; space; nextPutAll: (a <= b) printString; space.
	f nextPutAll: (a >= b) printString; space; nextPutAll: (a = b) printString; space; nextPutAll: (a ~= b) printString; space.
	f nextPutAll: (a bitAnd: b) printString; space; nextPutAll: (a bitOr: b) printString; space; nextPutAll: (a bitXor: b) printString; space.
	(b = 0 or: [a isKindOf: SmallInteger]) ifFalse: [
		f nextPutAll: (a // b) printString; space; nextPutAll: (a \\ b) printString; space.
		f nextPutAll: (a quo: b) printString; space; nextPutAll: (a / b) printString].
	f cr]].
IntTestValues do: [:a | -70 to: 70 by: 7 do: [:s | f nextPutAll: (a bitShift: s) printString; space]. f cr].
f nextPutAll: 200 factorial printString; cr; nextPutAll: (200 factorial // 100 factorial) printString; cr.
f nextPutAll: (100 factorial gcd: 30 factorial) printString; cr; nextPutAll: 'END'.
f close.
Smalltalk removeKey: #IntTestValues!
