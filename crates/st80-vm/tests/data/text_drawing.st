| s |
Display white.
s _ WriteStream on: (String new: 10).
1 to: 40 do: [:i | s nextPutAll: 'Line '; print: i; nextPutAll: ' the quick brown fox jumps over the lazy dog 0123456789 @#$%^&*() '; tab; nextPutAll: 'tabbed'; cr].
Smalltalk at: #TextTestString put: s contents!
| p r |
r _ 0@0 extent: 640@480.
p _ Paragraph withText: TextTestString asText style: TextStyle default copy compositionRectangle: (10@10 extent: 300@460) clippingRectangle: r.
p displayOn: Display at: 10@10 clippingBox: r rule: Form over mask: Form black!
| p |
p _ Paragraph withText: TextTestString asText style: TextStyle default copy compositionRectangle: (0@0 extent: 150@460) clippingRectangle: (0@0 extent: 640@480).
p displayOn: Display at: 320@10 clippingBox: (330@20 extent: 120@300) rule: Form reverse mask: Form black!
| b c |
b _ String new: 30.
b replaceFrom: 1 to: 10 with: 'abcdefghij' startingAt: 1.
b replaceFrom: 3 to: 12 with: b startingAt: 1.
c _ ByteArray new: 8. 1 to: 8 do: [:i | c at: i put: 64 + i].
c replaceFrom: 1 to: 3 withString: 'xyz' startingAt: 1.
b replaceFrom: 13 to: 20 withByteArray: c startingAt: 1.
(b copyFrom: 1 to: 20) displayAt: 460@300!
| pen |
pen _ Pen new. pen defaultNib: 2. pen place: 500@50. pen down.
1 to: 36 do: [:i | pen go: 60. pen turn: 100].
pen place: 470@330. pen goto: 630@470. pen goto: 600@340. pen goto: 471@460. pen goto: 470@330!
Smalltalk removeKey: #TextTestString!
