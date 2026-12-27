Object subclass: #ProcTest
	instanceVariableNames: 'log'
	classVariableNames: ''
	poolDictionaries: ''
	category: 'Host-Tests'!

!ProcTest methodsFor: 'running'!
log
	^log!
log: aCollection
	log _ aCollection!
logString
	| s |
	s _ WriteStream on: (String new: 100).
	log do: [:e | s print: e].
	^s contents!
down: n wait: a signal: b times: k tag: t
	"Go n sends deep, then wait on a and signal b, k times. Answer the sum
	of 1 to n. No blocks, so every send stays a method frame."

	n = 0 ifTrue: [^self wait: a signal: b times: k tag: t].
	^(self down: n - 1 wait: a signal: b times: k tag: t) + n!
wait: a signal: b times: k tag: t
	| i |
	i _ 0.
	[i < k] whileTrue: [a wait. log add: t. i _ i + 1. b signal].
	^0!
fib: n
	n < 2 ifTrue: [^n].
	^(self fib: n - 1) + (self fib: n - 2)!
fib: n yieldAt: m
	"Fibonacci, yielding the processor whenever n = m."

	n = m ifTrue: [log add: n. Processor yield].
	n < 2 ifTrue: [^n].
	^(self fib: n - 1 yieldAt: m) + (self fib: n - 2 yieldAt: m)!
down: n thenTerminate: aProcess
	"Go n sends deep, then terminate aProcess (perhaps the active one)."

	n = 0 ifTrue: [log add: #bottom. aProcess terminate. log add: #after. ^0].
	^(self down: n - 1 thenTerminate: aProcess) + n!
down: n thenSnapshot: aBoolean
	"Go n sends deep, snapshot there, and answer the sum of 1 to n."

	n = 0 ifTrue: [aBoolean ifTrue: [Smalltalk snapshot]. ^0].
	^(self down: n - 1 thenSnapshot: aBoolean) + n! !

| f t a b done r1 r2 count x h bg hd bd p q y1 y2 s |
f _ FileStream fileNamed: 'procs.txt'.

"Two processes deep in frames take turns on two semaphores."
t _ ProcTest new log: OrderedCollection new.
a _ Semaphore new. b _ Semaphore new. done _ Semaphore new.
p _ [r1 _ t down: 40 wait: a signal: b times: 20 tag: 1. done signal] newProcess.
q _ [r2 _ t down: 60 wait: b signal: a times: 20 tag: 2. done signal] newProcess.
p resume. q resume. a signal.
done wait. done wait.
f nextPutAll: 'pingpong '; print: r1; space; print: r2; space; nextPutAll: t logString; cr.

"A higher-priority process woken by the timer preempts a deep computation."
count _ 0. hd _ Semaphore new. bd _ Semaphore new.
h _ [10 timesRepeat: [(Delay forMilliseconds: 1) wait. count _ count + 1]. hd signal] newProcess.
h priority: Processor userInterruptPriority.
bg _ [x _ t fib: 24. bd signal] newProcess.
bg resume. h resume.
hd wait. bd wait.
f nextPutAll: 'preempt '; print: x; space; print: count; cr.

"Processes at one priority yield to each other deep in recursion."
t log: OrderedCollection new.
done _ Semaphore new.
p _ [y1 _ t fib: 14 yieldAt: 9. done signal] newProcess.
q _ [y2 _ t fib: 13 yieldAt: 9. done signal] newProcess.
p resume. q resume.
done wait. done wait.
f nextPutAll: 'yield '; print: y1; space; print: y2; space; print: t log size; cr.

"A process waiting deep in frames is terminated by another."
t log: OrderedCollection new.
a _ Semaphore new. r1 _ nil.
p _ [r1 _ t down: 50 wait: a signal: Semaphore new times: 1 tag: 1] newProcess.
p resume.
(Delay forMilliseconds: 5) wait.
p terminate.
a signal.
(Delay forMilliseconds: 5) wait.
f nextPutAll: 'terminate '; print: r1; space; print: p suspendedContext; space; print: t log size; cr.

"A process terminates itself deep in frames."
t log: OrderedCollection new. r1 _ nil.
p _ [r1 _ t down: 50 thenTerminate: Processor activeProcess] newProcess.
p resume.
(Delay forMilliseconds: 5) wait.
f nextPutAll: 'self-terminate '; print: r1; space; nextPutAll: t logString; cr.

"A process that yielded deep in recursion is suspended, then resumed."
t log: OrderedCollection new. done _ Semaphore new. y1 _ nil.
p _ [y1 _ t fib: 15 yieldAt: 12. done signal] newProcess.
p resume.
Processor yield.
p suspend.
s _ y1 printString.
(Delay forMilliseconds: 5) wait.
s _ s, ' ', y1 printString.
p resume.
done wait.
f nextPutAll: 'suspend '; nextPutAll: s; space; print: y1; cr.

f nextPutAll: 'END'.
f close!
