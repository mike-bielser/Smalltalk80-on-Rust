Object subclass: #CtxTest
	instanceVariableNames: 'log'
	classVariableNames: 'CannotLog'
	poolDictionaries: ''
	category: 'Host-Tests'!

!CtxTest class methodsFor: 'running'!
cannotLog
	^CannotLog!
cannotLog: aCollection
	CannotLog _ aCollection! !

!CtxTest methodsFor: 'running'!
log
	^log!
log: aCollection
	log _ aCollection!
describe: aContext
	"Selector, pc, stack pointer, receiver class and temporaries of
	aContext."

	| s |
	s _ WriteStream on: (String new: 100).
	s nextPutAll: aContext selector; space; print: aContext pc; space;
		print: (aContext instVarAt: 3); space; print: aContext receiver class.
	1 to: aContext method numTemps do: [:i | s space; print: (aContext tempAt: i)].
	^s contents!
walk: n
	"Go n sends deep, then describe the n + 1 contexts from here down."

	| c i |
	n = 0
		ifTrue:
			[c _ thisContext. i _ 0.
			[i <= 4] whileTrue: [log add: (self describe: c). c _ c sender. i _ i + 1].
			^0].
	^(self walk: n - 1) + n!
down: n thenValue: aBlock
	"Go n sends deep, then evaluate aBlock with n."

	| here |
	here _ n * 10.
	n = 0 ifTrue: [^aBlock value: here].
	^(self down: n - 1 thenValue: aBlock) + here!
returnFrom: n
	"A block that returns from this method, evaluated n sends deeper."

	self down: n thenValue: [:x | log add: #inBlock. ^x + 1000].
	log add: #notReached.
	^#notReached!
makeBlock
	"A block that returns from this method, which has returned by the time
	the block runs."

	^[:x | ^x]!
down: n thenStore: v
	"Go n sends deep, then store v into the first temporary of the frame 3
	sends up, and answer that temporary as each frame sees it."

	| mine |
	mine _ n.
	n = 0 ifTrue: [thisContext sender sender sender tempAt: 3 put: v. ^mine printString].
	^(self down: n - 1 thenStore: v), ' ', mine printString!
skip
	"Return straight to my sender's sender."

	thisContext swapSender: thisContext sender sender.
	^#skipped!
middle
	| r |
	log add: #beforeSkip.
	r _ self skip.
	log add: #afterSkip.
	^r!
outer
	| r |
	r _ self middle.
	log add: r.
	^r!
fields
	"This frame's own fields, read with instVarAt: and compared."

	| a b s |
	a _ 3. b _ 4.
	s _ WriteStream on: (String new: 40).
	s print: (thisContext instVarAt: 4) == thisContext method; space;
		print: (thisContext instVarAt: 6) == self; space;
		print: (thisContext instVarAt: 7); space;
		print: (thisContext instVarAt: 8); space;
		print: (thisContext instVarAt: 1) == thisContext sender.
	^s contents!
down: n wait: aSemaphore
	| here |
	here _ n + 100.
	n = 0 ifTrue: [aSemaphore wait. ^0].
	^(self down: n - 1 wait: aSemaphore) + here! !

!ContextPart methodsFor: 'private'!
cannotReturn: result
	"Test version: record the attempt and end the process."

	CtxTest cannotLog add: result; add: self class name.
	Processor activeProcess terminate! !

| f t r s p c |
f _ FileStream fileNamed: 'ctx.txt'.
t _ CtxTest new log: OrderedCollection new.

"Walking the sender chain from deep in frames."
r _ t walk: 6.
f nextPutAll: 'walk '; print: r; cr.
t log do: [:line | f nextPutAll: line; cr].

"A non-local return out of frames made after the block."
t log: OrderedCollection new.
r _ t returnFrom: 8.
f nextPutAll: 'nlr '; print: r; space; print: t log asArray; cr.

"A block whose home has returned."
CtxTest cannotLog: OrderedCollection new.
p _ [r _ (t makeBlock) value: 5. CtxTest cannotLog add: #continued] newProcess.
p resume.
(Delay forMilliseconds: 5) wait.
f nextPutAll: 'cannotReturn '; print: CtxTest cannotLog asArray; cr.

"Storing into a materialized sender's temporary."
r _ t down: 5 thenStore: 77.
f nextPutAll: 'store '; nextPutAll: r; cr.

"Context surgery: a return that skips a frame."
t log: OrderedCollection new.
r _ t outer.
f nextPutAll: 'swapSender '; print: r; space; print: t log asArray; cr.

"A frame reading its own fields."
f nextPutAll: 'fields '; nextPutAll: t fields; cr.

"Another process's stack, waiting deep in frames."
s _ Semaphore new. r _ nil.
p _ [r _ t down: 7 wait: s] newProcess.
p resume.
(Delay forMilliseconds: 5) wait.
c _ p suspendedContext.
f nextPutAll: 'other'; cr.
1 to: 4 do: [:i | f nextPutAll: (t describe: c); cr. c _ c sender].
s signal.
(Delay forMilliseconds: 5) wait.
f nextPutAll: 'other done '; print: r; cr.

f nextPutAll: 'END'.
f close!
