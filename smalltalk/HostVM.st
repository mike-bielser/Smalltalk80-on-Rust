"VM settings for the Smalltalk-80 V2 image, kept in the image. The VM
starts with every setting off, so an image that does not know them runs as
before; this class gives them to the VM when it is filed in, and again each
time the image starts, from SystemDictionary>>install (which runs after a
snapshot is resumed).

Generational garbage collection: most garbage collections look only at the
objects made since the last one, and the VM collects everything only when
that does not free enough. See Memory>>collect_young in
crates/st80-vm/src/memory.rs. Primitive 164, also unused by the Xerox image,
turns it on or off.

	HostVM generationalGC: false.	turns it off;
	HostVM generationalGC	answers the setting.

Stack contexts: a send makes no MethodContext object; the method runs as a
frame in the VM, and the VM makes the context object only when something
could see it (thisContext, a block, a process switch, a snapshot). See
crates/st80-vm/src/interpreter/context.rs. Primitive 165, unused by the
Xerox image, turns it on or off. Filing this in turns it on.

(Earlier versions also had context recycling, primitive 163. Method frames
replaced it; the VM still accepts the primitive from images that call it,
and does nothing. The class variable RecycleContexts is kept, unused, so
that filing this into an image with the earlier version changes nothing
else.)

	HostVM stackContexts: false.	turns it off;
	HostVM stackContexts	answers the setting."!

Object subclass: #HostVM
	instanceVariableNames: ''
	classVariableNames: 'GenerationalGC RecycleContexts StackContexts '
	poolDictionaries: ''
	category: 'System-Host'!

!HostVM class methodsFor: 'garbage collection'!
generationalGC
	"Answer whether the VM collects garbage by generations."

	^GenerationalGC == true!
generationalGC: aBoolean
	"Set whether the VM collects garbage by generations. The setting is
	kept in the image and given to the VM whenever the image starts."

	GenerationalGC _ aBoolean.
	self primGenerationalGC: aBoolean! !

!HostVM class methodsFor: 'stack contexts'!
stackContexts
	"Answer whether the VM runs methods as frames, making context
	objects only when they are needed."

	^StackContexts == true!
stackContexts: aBoolean
	"Set whether the VM runs methods as frames. The setting is kept in the
	image and given to the VM whenever the image starts."

	StackContexts _ aBoolean.
	self primStackContexts: aBoolean! !

!HostVM class methodsFor: 'initialize-release'!
install
	"Give the VM the settings kept in the image."

	self primGenerationalGC: self generationalGC.
	self primStackContexts: self stackContexts! !

!HostVM class methodsFor: 'private'!
primGenerationalGC: aBoolean
	"Turn generational garbage collection on or off. Answer the old
	setting, or nil if this VM does not offer it."

	<primitive: 164>
	^nil!
primStackContexts: aBoolean
	"Turn stack contexts on or off. Answer the old setting, or nil if this
	VM does not offer them."

	<primitive: 165>
	^nil! !

!SystemDictionary methodsFor: 'initialize-release'!
install
	"Get connected back up to the hardware after a snapshot or quit.
	(smalltalk/HostVM.st adds the last line: give the VM the settings kept
	in the image.)"

	"Call the initialization code that depends on system parameters,
	in case we are coming up on a system different from the one
	that we quit or snapshot on."
	CompiledMethod initialize.
	SmallInteger initialize.
	LargePositiveInteger initialize.
	LargeNegativeInteger initialize.

	DisplayScreen currentDisplay: Display.
	Cursor currentCursor: Cursor currentCursor.
	InputSensor install.
	LowSpaceProcess == nil ifFalse: [LowSpaceProcess terminate].
	LowSpaceSemaphore _ Semaphore new.
	LowSpaceProcess _ [self lowSpaceNotificationLoop] newProcess.
	LowSpaceProcess priority: Processor lowIOPriority.
	LowSpaceProcess resume.
	self resetSpaceLimits.
	HostVM install! !

HostVM generationalGC: true.
HostVM stackContexts: true.
Transcript
	show: 'Generational GC ', (HostVM generationalGC ifTrue: ['on'] ifFalse: ['off']);
	show: ', stack contexts ', (HostVM stackContexts ifTrue: ['on.'] ifFalse: ['off.']); cr!
